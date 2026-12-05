use ai_providers::{Anthropic, CarryKey, LiveClient, LiveConfig, Secret};
use ai_server::{
    Service,
    config::{CALLS_IN_FLIGHT_MAX, Config, DRAIN, LIVE_SESSIONS_MAX, SWEEP_EVERY},
    internal_router,
    ledger::{database, ledger_ready, lifecycle},
    listeners, now,
    policy::Policy,
    public_router,
    telemetry::{self, Failure, LedgerOperation, report_events},
};
use ai_storage::Ledger;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

const HOUSEKEEPING_EVERY: Duration = Duration::from_secs(1);
const DRAIN_CHECK_EVERY: Duration = Duration::from_millis(100);
const MAINTENANCE_CLOSE_WAIT: Duration = Duration::from_secs(5);

#[tokio::main]
async fn main() {
    if let Err(code) = run().await {
        eprintln!("windmill-ai: {code}");
        std::process::exit(1);
    }
}

async fn run() -> Result<(), &'static str> {
    let config = Arc::new(Config::from_environment(|key| std::env::var(key).ok())?);
    let _sentry = telemetry::start(&config);
    let policy = std::fs::read_to_string("config/tiers.toml")
        .map_err(|_| ("tiers_unreadable", None))
        .and_then(|tiers| {
            let prices = std::fs::read_to_string("config/prices.toml")
                .map_err(|_| ("prices_unreadable", None))?;
            Policy::parse(&tiers, &prices).map_err(|rule| ("policy_invalid", Some(rule.0)))
        })
        .map_err(|(code, rule)| {
            telemetry::report_failure(Failure::PolicyLoad, code, rule);
            code
        })?;
    let policy = Arc::new(policy);
    let ledger = database(
        LedgerOperation::Connect,
        Ledger::connect(
            &config.database_url,
            policy.tiers.clone(),
            policy.prices.clone(),
        ),
    )
    .await
    .map_err(|_| "database_unavailable")?;
    if !database(LedgerOperation::AcquireLock, ledger.acquire_lock())
        .await
        .map_err(|_| "lock_unavailable")?
    {
        return Err("already_running");
    }
    let sweep_start = Instant::now();
    report_events(
        database(LedgerOperation::Sweep, ledger.sweep(&[], now()))
            .await
            .map_err(|_| "sweep_unavailable")?
            .failures,
        sweep_start.elapsed(),
    );
    let text = config
        .anthropic_key
        .clone()
        .map(|key| {
            Anthropic::new(
                &config.anthropic_url,
                Secret::new(key),
                CarryKey::new(config.carry_key),
            )
        })
        .transpose()
        .map_err(|_| "anthropic_configuration")?
        .map(Arc::new);
    let live = config
        .openai_key
        .clone()
        .map(|key| {
            LiveClient::new(LiveConfig {
                url: config.openai_url.clone(),
                key: Secret::new(key),
                model: policy.tiers.transcription.model.clone(),
                delay: policy.tiers.transcription.delay.clone(),
            })
        })
        .transpose()
        .map_err(|_| "live_configuration")?
        .map(Arc::new);
    let service = Arc::new(Service::new(
        config.clone(),
        ledger,
        policy,
        text,
        live,
        Arc::new(now),
    ));
    let public = TcpListener::bind(config.public_address)
        .await
        .map_err(|_| {
            telemetry::report_failure(Failure::ListenerPublicBind, "bind_failed", None);
            "public_bind"
        })?;
    let internal = TcpListener::bind(config.internal_address)
        .await
        .map_err(|_| {
            telemetry::report_failure(Failure::ListenerInternalBind, "bind_failed", None);
            "internal_bind"
        })?;
    let stop = CancellationToken::new();
    let public_task = tokio::spawn(listeners::serve(
        public,
        public_router(service.clone()),
        stop.clone(),
    ));
    let internal_task = tokio::spawn(listeners::serve(
        internal,
        internal_router(service.clone()),
        stop.clone(),
    ));
    let cleanup_service = service.clone();
    let cleanup_stop = stop.clone();
    let cleanup = tokio::spawn(async move {
        let mut tick = tokio::time::interval(HOUSEKEEPING_EVERY);
        loop {
            tokio::select! {
                _=cleanup_stop.cancelled()=>break,
                _=tick.tick()=>{
                    cleanup_service.results.prune();
                    cleanup_service.pictures.prune(Instant::now());
                    cleanup_service.rates.prune();
                    cleanup_service.refusal_counts.flush();
                }
            }
        }
    });
    let maintenance_service = service.clone();
    let maintenance_stop = stop.clone();
    let maintenance = tokio::spawn(async move {
        let mut tick = tokio::time::interval(HOUSEKEEPING_EVERY);
        let mut sweep = Instant::now();
        loop {
            tokio::select! {
                _ = maintenance_stop.cancelled() => break,
                _ = tick.tick() => {
                    if sweep.elapsed() >= SWEEP_EVERY {
                        sweep = Instant::now();
                        let ready = ledger_ready(&maintenance_service.ledger).await;
                        if !ready {
                            let _ = database(
                                LedgerOperation::AcquireLock,
                                maintenance_service.ledger.acquire_lock(),
                            ).await;
                        }
                        if ready || ledger_ready(&maintenance_service.ledger).await {
                            let _lifecycle = match lifecycle(&maintenance_service).await {
                                Ok(guard) => guard,
                                Err(_) => continue,
                            };
                            let active = maintenance_service.active.lock()
                                .unwrap_or_else(|error| error.into_inner())
                                .iter().copied().collect::<Vec<_>>();
                            let sweep_start = Instant::now();
                            if let Ok(outcome) = database(
                                LedgerOperation::Sweep,
                                maintenance_service.ledger.sweep(&active, maintenance_service.now()),
                            ).await {
                                report_events(outcome.failures, sweep_start.elapsed());
                            }
                        }
                    }
                    let events_start = Instant::now();
                    if let Ok(events) = database(
                        LedgerOperation::DrainEvents,
                        maintenance_service.ledger.drain_events(),
                    ).await {
                        for event in &events {
                            if let ai_domain::LedgerEvent::SweepEnd { call_id, .. } = event {
                                maintenance_service.results.remove(&call_id.to_string());
                            }
                        }
                        report_events(events, events_start.elapsed());
                    }
                }
            }
        }
    });
    #[cfg(unix)]
    {
        let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .map_err(|_| "signal_configuration")?;
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {},
            _ = term.recv() => {},
        }
    }
    #[cfg(not(unix))]
    tokio::signal::ctrl_c()
        .await
        .map_err(|_| "signal_configuration")?;
    let start = Instant::now();
    service.drain.cancel();
    while start.elapsed() < DRAIN
        && (service.calls.available_permits() < CALLS_IN_FLIGHT_MAX
            || service.sessions.available_permits() < LIVE_SESSIONS_MAX)
    {
        tokio::time::sleep(DRAIN_CHECK_EVERY).await;
    }
    stop.cancel();
    let _ = public_task.await;
    let _ = internal_task.await;
    let _ = tokio::time::timeout(MAINTENANCE_CLOSE_WAIT, maintenance).await;
    let _ = cleanup.await;
    service.refusal_counts.flush();
    Ok(())
}

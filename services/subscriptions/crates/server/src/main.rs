use std::panic::AssertUnwindSafe;
use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};
use std::{env, fs, io};

use app_store::server_api::{AppStoreApi, Hosts, ServerApi};
use app_store::verification::SignedDataVerifier;
use domain::Environment;
use futures_util::FutureExt;
use play_store::developer_api::DeveloperApi;
use play_store::push::PushVerifier;
use server::config::{
    AppStoreApiConfig, AppStoreApiKey, Config, DatabaseConfig, PlayStoreSettings,
    ReplayHistoryConfig,
};
use server::internal;
use server::listeners::Listener;
use server::store_doors::{self, AppStoreDoor, PlayStoreDoor};
use server::sweep::{self, HourlySweep, Sweep};
use server::telemetry;
use storage::{DatabaseUrl, Ledger, StorageError, Transfer};
use tokio::net::TcpListener;
use tokio::runtime::Runtime;
use tokio::signal::unix::{SignalKind, signal};
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;
use tracing_subscriber::filter::{LevelFilter, Targets};
use tracing_subscriber::prelude::*;

// Docker kills 10 s after SIGTERM: 6 s for open connections, the deliveries being applied and the ledger's
// connections, then at most 3 s for Sentry.
const DRAIN_BOUND: Duration = Duration::from_secs(6);

// How many times `subscriptions test-notification` checks Apple for the test notification's delivery status, spaced
// one second apart.
const TEST_NOTIFICATION_POLLS: usize = 10;
const TEST_NOTIFICATION_POLL_EVERY: Duration = Duration::from_secs(1);

const TRANSFER_OPERATION: &str = "operator.transfer_binding";

enum ReplayWindow {
    SinceHours(u64),
    Range { from_ms: i64, to_ms: i64 },
}

fn parse_environment(value: &str) -> Option<Environment> {
    match value {
        "sandbox" => Some(Environment::Sandbox),
        "production" => Some(Environment::Production),
        _ => None,
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        [] => run_server(),
        ["test-notification", environment] => match parse_environment(environment) {
            Some(environment) => run_test_notification(environment),
            None => usage_error(),
        },
        ["replay-history", environment, "--since-hours", hours] => {
            let Some(environment) = parse_environment(environment) else {
                return usage_error();
            };
            let Some(hours) = hours.parse::<u64>().ok().filter(|&hours| hours > 0) else {
                return usage_error();
            };
            run_replay_history(environment, ReplayWindow::SinceHours(hours))
        }
        [
            "replay-history",
            environment,
            "--from-ms",
            from,
            "--to-ms",
            to,
        ] => {
            let Some(environment) = parse_environment(environment) else {
                return usage_error();
            };
            let (Ok(from_ms), Ok(to_ms)) = (from.parse::<i64>(), to.parse::<i64>()) else {
                return usage_error();
            };
            if from_ms < 0 || to_ms < from_ms {
                return usage_error();
            }
            run_replay_history(environment, ReplayWindow::Range { from_ms, to_ms })
        }
        ["transfer-binding", subscription_id, target_account_id] => {
            run_transfer_binding(subscription_id, target_account_id)
        }
        _ => usage_error(),
    }
}

fn init_cli_logging() {
    let own_lines = Targets::new()
        .with_targets(telemetry::SERVICE_CRATES.map(|name| (name, LevelFilter::INFO)));
    tracing_subscriber::registry()
        .with(own_lines)
        .with(telemetry::json_lines(io::stdout))
        .init();
}

fn usage_error() -> ExitCode {
    init_cli_logging();
    tracing::error!(
        "usage: subscriptions [test-notification <sandbox|production> | \
         replay-history <sandbox|production> (--since-hours <n> | --from-ms <ms> --to-ms <ms>) | \
         transfer-binding <subscription-uuid> <target-account-uuid>]"
    );
    ExitCode::FAILURE
}

fn hosts_for(test_url: Option<&reqwest::Url>) -> Hosts {
    match test_url {
        None => Hosts::apple(),
        Some(url) => Hosts {
            production: url.clone(),
            sandbox: url.clone(),
        },
    }
}

fn load_verifier(test_root: Option<&Path>) -> Option<SignedDataVerifier> {
    match test_root {
        None => Some(SignedDataVerifier::windmill(SystemTime::now)),
        Some(path) => match fs::read(path)
            .map(|root| SignedDataVerifier::windmill_also_trusting(&root, SystemTime::now))
        {
            Ok(Ok(verifier)) => Some(verifier),
            _ => {
                let variable = "SUBSCRIPTIONS_APP_STORE_TEST_ROOT";
                tracing::error!(variable, "{variable} names no certificate to trust");
                None
            }
        },
    }
}

fn build_cli_runtime() -> Option<Runtime> {
    match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => Some(runtime),
        Err(error) => {
            tracing::error!(error = ?error.kind(), "runtime refused");
            None
        }
    }
}

fn elapsed_ms(elapsed: Duration) -> f64 {
    (elapsed.as_secs_f64() * 100_000.0).round() / 100.0
}

async fn open_cli_ledger(url: &DatabaseUrl) -> Option<Ledger> {
    match Ledger::open(url).await {
        Ok(ledger) => Some(ledger),
        Err(failure) => {
            tracing::error!(
                operation = "ledger.open",
                code = failure.code(),
                sqlstate = failure.sqlstate(),
                "ledger.open failed"
            );
            None
        }
    }
}

fn run_test_notification(environment: Environment) -> ExitCode {
    init_cli_logging();
    let config = match AppStoreApiConfig::from_environment(|variable| env::var(variable).ok()) {
        Ok(config) => config,
        Err(refusal) => {
            tracing::error!(variable = refusal.variable, "{refusal}");
            return ExitCode::FAILURE;
        }
    };
    let api = ServerApi::new(
        config.key,
        hosts_for(config.test_url.as_ref()),
        SystemTime::now,
    );
    let Some(runtime) = build_cli_runtime() else {
        return ExitCode::FAILURE;
    };
    let started = Instant::now();
    let outcome = runtime.block_on(store_doors::run_test_notification(
        &api,
        environment,
        TEST_NOTIFICATION_POLLS,
        TEST_NOTIFICATION_POLL_EVERY,
    ));
    outcome.log(environment, started.elapsed());
    if outcome.succeeded() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn run_replay_history(environment: Environment, window: ReplayWindow) -> ExitCode {
    init_cli_logging();
    let config = match ReplayHistoryConfig::from_environment(|variable| env::var(variable).ok()) {
        Ok(config) => config,
        Err(refusal) => {
            tracing::error!(variable = refusal.variable, "{refusal}");
            return ExitCode::FAILURE;
        }
    };
    let Some(verifier) = load_verifier(config.app_store_test_root.as_deref()) else {
        return ExitCode::FAILURE;
    };
    let Some(runtime) = build_cli_runtime() else {
        return ExitCode::FAILURE;
    };
    let api: Arc<dyn AppStoreApi> = Arc::new(ServerApi::new(
        config.api.key,
        hosts_for(config.api.test_url.as_ref()),
        SystemTime::now,
    ));
    runtime.block_on(async move {
        let Some(ledger) = open_cli_ledger(&config.database_url).await else {
            return ExitCode::FAILURE;
        };
        let app_store = AppStoreDoor::new(ledger.clone(), verifier, Some(api), SystemTime::now);
        let (start_date, end_date) = match window {
            ReplayWindow::SinceHours(hours) => {
                let end_date = app_store.now().epoch_millis();
                let max_window_ms = sweep::history_max_window(environment).as_millis() as u64;
                let requested_ms = hours.saturating_mul(3_600_000).min(max_window_ms) as i64;
                (end_date.saturating_sub(requested_ms), end_date)
            }
            ReplayWindow::Range { from_ms, to_ms } => (from_ms, to_ms),
        };
        let sweep = HourlySweep::new(ledger.clone(), app_store);
        let pass = sweep
            .replay_history_window(
                environment,
                start_date,
                end_date,
                false,
                &CancellationToken::new(),
            )
            .await;
        ledger.close().await;
        // A window Apple would not serve, as production's before the app's release, was not replayed.
        if pass.ok() && !pass.unreleased {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        }
    })
}

fn run_transfer_binding(subscription_id: &str, target_account_id: &str) -> ExitCode {
    init_cli_logging();
    let started = Instant::now();
    let refused = |code: &'static str| {
        tracing::warn!(
            operation = TRANSFER_OPERATION,
            outcome = "refused",
            code,
            duration_ms = elapsed_ms(started.elapsed()),
            "{TRANSFER_OPERATION}"
        );
        ExitCode::FAILURE
    };
    let Some(subscription_id) = internal::canonical_id(subscription_id) else {
        return refused("invalid_subscription_id");
    };
    let Some(target_account_id) = internal::canonical_id(target_account_id) else {
        return refused("invalid_account_id");
    };
    let config = match DatabaseConfig::from_environment(|variable| env::var(variable).ok()) {
        Ok(config) => config,
        Err(refusal) => {
            tracing::error!(variable = refusal.variable, "{refusal}");
            return ExitCode::FAILURE;
        }
    };
    let Some(runtime) = build_cli_runtime() else {
        return ExitCode::FAILURE;
    };
    runtime.block_on(async move {
        let Some(ledger) = open_cli_ledger(&config.database_url).await else {
            return ExitCode::FAILURE;
        };
        let outcome = ledger
            .transfer_binding(subscription_id, target_account_id)
            .await;
        ledger.close().await;
        let duration_ms = elapsed_ms(started.elapsed());
        match outcome {
            Ok(Transfer::Transferred {
                previous_account_id,
                seqs,
            }) => {
                tracing::info!(
                    operation = TRANSFER_OPERATION,
                    outcome = "transferred",
                    had_previous_account = previous_account_id.is_some(),
                    events = seqs.len(),
                    newest_seq = seqs.last().copied(),
                    duration_ms,
                    "{TRANSFER_OPERATION}"
                );
                ExitCode::SUCCESS
            }
            Ok(Transfer::AlreadyBound) => {
                tracing::info!(
                    operation = TRANSFER_OPERATION,
                    outcome = "already_bound",
                    duration_ms,
                    "{TRANSFER_OPERATION}"
                );
                ExitCode::SUCCESS
            }
            Ok(Transfer::UnknownSubscription) => refused("unknown_subscription"),
            Ok(Transfer::AccountErased) => refused("account_erased"),
            Err(failure) => {
                tracing::error!(
                    operation = TRANSFER_OPERATION,
                    outcome = "failed",
                    code = failure.code(),
                    sqlstate = failure.sqlstate(),
                    duration_ms,
                    "{TRANSFER_OPERATION}"
                );
                ExitCode::FAILURE
            }
        }
    })
}

fn run_server() -> ExitCode {
    let config = match Config::from_environment(|variable| env::var(variable).ok()) {
        Ok(config) => config,
        Err(refusal) => {
            init_cli_logging();
            tracing::error!(variable = refusal.variable, "{refusal}");
            return ExitCode::FAILURE;
        }
    };

    // Sentry starts before the runtime, so the hub of every worker thread inherits its client.
    let _sentry = telemetry::start(&config);
    tracing::info!(
        environment = config.environment,
        release = config.release.as_deref(),
        panic_route_enabled = config.panic_route_enabled,
        app_store_test_root = config.app_store_test_root.is_some(),
        app_store_api = config.app_store_api.key().is_some(),
        app_store_api_test_url = config.app_store_api_test_url.is_some(),
        play_store = config.play_store.access().is_some(),
        play_store_test_url = config.play_store_test_url.is_some(),
        internal_token_set = config.internal_token.is_some(),
        "starting"
    );
    if let AppStoreApiKey::Lacking(unset) = &config.app_store_api {
        for variable in unset {
            tracing::warn!(
                variable,
                "{variable} is not set, so the App Store Server API is off"
            );
        }
    }
    match &config.play_store {
        PlayStoreSettings::Unset | PlayStoreSettings::Set(_) => {}
        PlayStoreSettings::Lacking(unset) => {
            for variable in unset {
                tracing::warn!(
                    variable,
                    "{variable} is not set, so Google Play's door is not opened"
                );
            }
        }
        PlayStoreSettings::Refused(refusal) => {
            let operation = "store.open";
            let code = "play_settings_refused";
            let sentry_event_id = telemetry::report(sentry::Level::Error, operation, code, None);
            tracing::error!(
                operation,
                code,
                variable = refusal.variable,
                sentry_event_id,
                "{refusal}, so Google Play's door is not opened"
            );
        }
    }

    // Apple's pinned root, and in a test deployment also the root the test signer signs under.
    let Some(verifier) = load_verifier(config.app_store_test_root.as_deref()) else {
        return ExitCode::FAILURE;
    };

    match Runtime::new() {
        Ok(runtime) => runtime.block_on(serve(config, verifier)),
        Err(error) => {
            tracing::error!(error = ?error.kind(), "runtime refused");
            ExitCode::FAILURE
        }
    }
}

async fn serve(config: Config, verifier: SignedDataVerifier) -> ExitCode {
    let (mut terminate, mut interrupt) = match (
        signal(SignalKind::terminate()),
        signal(SignalKind::interrupt()),
    ) {
        (Ok(terminate), Ok(interrupt)) => (terminate, interrupt),
        _ => {
            tracing::error!("signal handlers refused");
            return ExitCode::FAILURE;
        }
    };

    // The ledger is migrated before either listener binds, so no door ever answers over an older schema.
    let opened = async {
        let ledger = Ledger::open(&config.database_url).await?;
        let epoch = ledger.epoch().await?;
        Ok::<_, StorageError>((ledger, epoch))
    };
    let ledger = match opened.await {
        Ok((ledger, epoch)) => {
            tracing::info!(%epoch, "ledger open");
            ledger
        }
        Err(failure) => {
            telemetry::report_failure("ledger.open", failure.code(), failure.sqlstate());
            return ExitCode::FAILURE;
        }
    };

    // Apple's hosts, or in a test deployment an Apple of the test's own answering for both environments.
    let api: Option<Arc<dyn AppStoreApi>> = config.app_store_api.key().map(|key| {
        let hosts = hosts_for(config.app_store_api_test_url.as_ref());
        Arc::new(ServerApi::new(key.clone(), hosts, SystemTime::now)) as Arc<dyn AppStoreApi>
    });
    let app_store = AppStoreDoor::new(ledger.clone(), verifier, api, SystemTime::now);
    // Google's hosts, or in a test deployment a Google of the test's own.
    let play_store = config.play_store.access().map(|access| {
        let hosts = match &config.play_store_test_url {
            Some(url) => play_store::developer_api::Hosts::at(url),
            None => play_store::developer_api::Hosts::google(),
        };
        let verifier = PushVerifier::new(access.push.clone(), hosts.keys.clone());
        let api = DeveloperApi::new(access.key.clone(), hosts, SystemTime::now);
        PlayStoreDoor::new(ledger.clone(), verifier, Arc::new(api), SystemTime::now)
    });
    let stop = CancellationToken::new();
    let mut running = JoinSet::new();
    for listener in [Listener::Public, Listener::Internal] {
        let address = listener.address(&config);
        let socket = match TcpListener::bind(address).await {
            Ok(socket) => socket,
            Err(error) => {
                let kind = error.kind();
                tracing::error!(listener = listener.label(), %address, ?kind, "listener refused");
                return ExitCode::FAILURE;
            }
        };
        let bound = socket.local_addr().unwrap_or(address);
        tracing::info!(listener = listener.label(), address = %bound, "listening");
        let doors = match listener {
            Listener::Public => store_doors::router(app_store.clone(), play_store.clone()),
            Listener::Internal => internal::doors(
                config.internal_token.clone(),
                ledger.clone(),
                store_doors::internal_router(app_store.clone(), play_store.clone()),
            ),
        };
        let bounds = listener.bounds();
        let router = listener.router(&config, ledger.clone(), doors, bounds);
        let stop = stop.clone();
        running.spawn(async move {
            let served = AssertUnwindSafe(listener.serve(socket, router, bounds, stop))
                .catch_unwind()
                .await;
            (
                listener,
                if served.is_ok() {
                    "returned"
                } else {
                    "panicked"
                },
            )
        });
    }

    // On start, so what the last run kept and left unsettled is applied first and missed history is recovered, then
    // step 1, store hints and acknowledgements every minute and steps 2 to 4 every hour.
    let sweep = tokio::spawn(
        Sweep::new(
            ledger.clone(),
            app_store.clone(),
            play_store.clone(),
            sweep::EVERY,
            sweep::HOURLY,
        )
        .run(stop.clone()),
    );

    let signal = tokio::select! {
        _ = terminate.recv() => "SIGTERM",
        _ = interrupt.recv() => "SIGINT",
        Some(Ok((listener, why))) = running.join_next() => {
            tracing::error!(listener = listener.label(), why, "listener stopped by itself");
            return ExitCode::FAILURE;
        }
    };

    // Both listeners stop accepting at once and the sweep stops after the row it is applying; each listener then waits
    // for the requests it is answering, each store's door for the deliveries it is applying, and the ledger's
    // connections close once nothing holds one.
    tracing::info!(signal, "stopping");
    stop.cancel();
    let drained = async {
        running.join_all().await;
        let _ = sweep.await;
        app_store.drain().await;
        if let Some(play_store) = &play_store {
            play_store.drain().await;
        }
        ledger.close().await;
    };
    if tokio::time::timeout(DRAIN_BOUND, drained).await.is_ok() {
        tracing::info!("stopped");
        return ExitCode::SUCCESS;
    }
    // Whatever was kept and not applied is applied by the next start's sweep; a delivery not kept yet is sent again.
    let abandoned_deliveries = app_store.deliveries_under_way()
        + play_store
            .as_ref()
            .map_or(0, PlayStoreDoor::deliveries_under_way);
    let sentry_event_id = (abandoned_deliveries > 0)
        .then(|| {
            telemetry::report(
                sentry::Level::Error,
                "store.notification",
                "abandoned",
                None,
            )
        })
        .flatten();
    tracing::warn!(
        drain_bound_s = DRAIN_BOUND.as_secs(),
        abandoned_deliveries,
        sentry_event_id,
        "stopped with requests still in flight"
    );
    ExitCode::SUCCESS
}

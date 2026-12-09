use analytics_service::cycle::Health;
use analytics_service::telemetry::{self, Failure};
use analytics_service::{Config, Pace, SHUTDOWN};
use analytics_storage::Store;
use std::io;
use std::process::exit;
use std::time::SystemTime;
use tokio::signal::unix::{SignalKind, signal};
use tokio_util::sync::CancellationToken;

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    match arguments.as_slice() {
        [] => serve(),
        [command] if command == "health" => health(),
        _ => {
            eprintln!("analytics: usage: analytics [health]");
            exit(2);
        }
    }
}

// The image's HEALTHCHECK: ready while the cycle loop, which starts once the database is migrated, makes progress.
fn health() {
    if Health::in_temp_dir().fresh(SystemTime::now()) {
        println!("ready");
        return;
    }
    println!("not ready");
    exit(1);
}

#[tokio::main]
async fn serve() {
    if let Err(code) = run().await {
        eprintln!("analytics: {code}");
        exit(1);
    }
}

async fn run() -> Result<(), &'static str> {
    let config = Config::from_environment(|key| std::env::var(key).ok())?;
    let store = Store::new(&config.database_url).map_err(|_| "ANALYTICS_DATABASE_URL")?;
    let _sentry = telemetry::start(&config, io::stdout);
    let mut terminate = signal(SignalKind::terminate()).map_err(|_| "signal_configuration")?;
    let mut interrupt = signal(SignalKind::interrupt()).map_err(|_| "signal_configuration")?;
    tracing::info!(
        operation = "service.start",
        product = "analytics",
        release = config.release.as_deref(),
        sentry = config.sentry.is_some(),
        ai = config.ai.is_some(),
        backend = config.backend.is_some(),
        "started"
    );
    let stop = CancellationToken::new();
    let mut service = tokio::spawn(analytics_service::run(
        store,
        config.ai,
        config.backend,
        Pace::PRODUCTION,
        Health::in_temp_dir(),
        stop.clone(),
    ));
    let received = tokio::select! {
        _ = terminate.recv() => "SIGTERM",
        _ = interrupt.recv() => "SIGINT",
        _ = &mut service => return Err("loop_ended"),
    };
    stop.cancel();
    if tokio::time::timeout(SHUTDOWN, service).await.is_err() {
        telemetry::report_failure(Failure::ServiceStop, "timeout");
        return Ok(());
    }
    tracing::info!(
        operation = "service.stop",
        product = "analytics",
        signal = received,
        "stopped"
    );
    Ok(())
}

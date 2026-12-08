use std::io;
use tokio::signal::unix::{SignalKind, signal};
use tracing_subscriber::filter::{LevelFilter, Targets};
use tracing_subscriber::prelude::*;

// Only the service's own lines are written: a dependency's could carry a URL or a secret (§11).
const SERVICE_CRATES: [&str; 4] = [
    "analytics",
    "analytics_sources",
    "analytics_storage",
    "analytics_telegram",
];

struct Config {
    release: Option<String>,
}

impl Config {
    fn from_environment(read: impl Fn(&str) -> Option<String>) -> Self {
        Self {
            release: read("SENTRY_RELEASE").filter(|value| !value.is_empty()),
        }
    }
}

#[tokio::main]
async fn main() {
    if let Err(code) = run().await {
        eprintln!("analytics: {code}");
        std::process::exit(1);
    }
}

async fn run() -> Result<(), &'static str> {
    let config = Config::from_environment(|key| std::env::var(key).ok());
    tracing_subscriber::registry()
        .with(Targets::new().with_targets(SERVICE_CRATES.map(|name| (name, LevelFilter::INFO))))
        .with(
            tracing_subscriber::fmt::layer()
                .json()
                .flatten_event(true)
                .with_current_span(true)
                .with_span_list(false)
                .with_target(false)
                .with_writer(io::stdout),
        )
        .init();
    let mut terminate = signal(SignalKind::terminate()).map_err(|_| "signal_configuration")?;
    let mut interrupt = signal(SignalKind::interrupt()).map_err(|_| "signal_configuration")?;
    tracing::info!(
        operation = "service.start",
        product = "analytics",
        release = config.release.as_deref(),
        "started"
    );
    let received = tokio::select! {
        _ = terminate.recv() => "SIGTERM",
        _ = interrupt.recv() => "SIGINT",
    };
    tracing::info!(
        operation = "service.stop",
        product = "analytics",
        signal = received,
        "stopped"
    );
    Ok(())
}

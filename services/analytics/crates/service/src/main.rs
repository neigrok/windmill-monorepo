use analytics_service::cycle::Health;
use analytics_service::telemetry::{self, Failure};
use analytics_service::{Config, Pace, SHUTDOWN, Service, rules_file};
use analytics_storage::Store;
use std::io;
use std::path::Path;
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
    // The rules file is told by its rule's position, the problem's name and a field's name alone, never by a value.
    let rules = rules_file::load(Path::new("config/rules.toml")).map_err(|error| {
        let cause = error.problem.label();
        let rule = error.rule.as_ref().map(|place| place.index);
        let id = error
            .rule
            .as_ref()
            .and_then(|place| place.id.as_ref())
            .map(|id| id.as_str());
        let field = error.problem.field();
        let line = error.problem.line();
        let (rule_tag, line_tag) = (
            rule.map(|index| index.to_string()),
            line.map(|line| line.to_string()),
        );
        let tags: Vec<(&str, &str)> = [
            ("rule", rule_tag.as_deref()),
            ("id", id),
            ("field", field),
            ("line", line_tag.as_deref()),
        ]
        .into_iter()
        .filter_map(|(name, value)| Some((name, value?)))
        .collect();
        let sentry_event_id = telemetry::report(Failure::ConfigLoad, cause, &tags);
        tracing::error!(
            operation = "config.load",
            product = "analytics",
            cause,
            rule,
            id,
            field,
            line,
            sentry_event_id,
            "config.load failed"
        );
        "config.load"
    })?;
    tracing::info!(
        operation = "service.start",
        product = "analytics",
        release = config.release.as_deref(),
        sentry = config.sentry.is_some(),
        ai = config.ai.is_some(),
        backend = config.backend.is_some(),
        telegram = config.sink.is_some(),
        report = config.report.is_some(),
        rules = rules.all().len(),
        "started"
    );
    let stop = CancellationToken::new();
    let service = Service {
        store,
        ai: config.ai,
        backend: config.backend,
        rules,
        sink: config.sink,
        report: config.report,
        pace: Pace::PRODUCTION,
        health: Health::in_temp_dir(),
    };
    let mut service = tokio::spawn(service.run(stop.clone()));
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

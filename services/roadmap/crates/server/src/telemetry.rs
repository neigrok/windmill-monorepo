use std::io;
use std::sync::Arc;
use std::time::Duration;

use sentry::integrations::tracing::{BreadcrumbLayer, ErrorLayer};
use sentry::transports::ReqwestHttpTransportOptions;
use sentry::{ClientInitGuard, ClientOptions, Transport, TransportFactory, TransportOptions};
use tracing::subscriber::SetGlobalDefaultError;
use tracing::{Event, Level, Subscriber};
use tracing_subscriber::Layer;
use tracing_subscriber::filter::{LevelFilter, Targets};
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::layer::{Context, SubscriberExt};
use tracing_subscriber::registry::LookupSpan;

use crate::config::TelemetryConfig;

// JSON lines on stdout and errors to Sentry, no roadmap text, credential or client address a field of either.
pub struct Telemetry {
    sentry: ClientInitGuard,
}

impl Telemetry {
    // The crates whose lines are kept: the service's and the sync library's, not those of what they use.
    pub const CRATES: [&str; 6] = [
        "windmill_roadmap",
        "server",
        "sync_core",
        "sync_server",
        "sync_postgres",
        "sync_http",
    ];

    // Sentry is given this long to send what is queued as the service stops, and each report this long.
    pub const FLUSH: Duration = Duration::from_secs(2);
    pub const SEND: Duration = Duration::from_secs(2);

    pub fn start(config: &TelemetryConfig) -> Result<Self, SetGlobalDefaultError> {
        tracing::subscriber::set_global_default(Self::subscriber(io::stdout))?;

        let mut options = ClientOptions::new();
        options.dsn = config.dsn().cloned();
        options.release = config.release().map(|release| release.to_owned().into());
        options.environment = config.environment().map(|environment| environment.to_owned().into());
        options.in_app_include = Self::CRATES.to_vec();
        options.shutdown_timeout = Self::FLUSH;
        options.transport = Some(Arc::new(BoundedSends));
        let sentry = sentry::init(options);
        if !sentry.is_enabled() {
            tracing::warn!("Sentry hears nothing: SENTRY_DSN is not set");
        }

        // A panic is one ERROR line, which the ErrorLayer sends to Sentry as its one report.
        std::panic::set_hook(Box::new(|panic| {
            let location = panic.location().map(|at| format!("{}:{}", at.file(), at.line()));
            let location = location.unwrap_or_else(|| "an unknown place".to_owned());

            tracing::error!(location, "a thread panicked");
        }));

        Ok(Self { sentry })
    }

    // Whose lines are kept is decided once, for every layer, so no layer holds a verdict of its own between a question and its line.
    pub fn subscriber<W>(writer: W) -> impl Subscriber + Send + Sync
    where
        W: for<'writer> MakeWriter<'writer> + Send + Sync + 'static,
    {
        let kept = Targets::new().with_targets(Self::CRATES.map(|name| (name, LevelFilter::INFO)));
        tracing_subscriber::registry()
            .with(Self::json_lines(writer))
            .with(SentryReports::new(
                ErrorLayer::new(),
                BreadcrumbLayer::new(),
            ))
            .with(kept)
    }

    pub fn json_lines<S, W>(writer: W) -> impl Layer<S>
    where
        S: Subscriber + for<'span> LookupSpan<'span>,
        W: for<'writer> MakeWriter<'writer> + Send + Sync + 'static,
    {
        tracing_subscriber::fmt::layer()
            .json()
            .flatten_event(true)
            .with_current_span(true)
            .with_span_list(false)
            .with_target(false)
            .with_writer(writer)
    }

    // What Sentry holds is sent before the service exits.
    pub fn stop(self) {
        self.sentry.flush(Some(Self::FLUSH));
    }
}

// Lines as a test reads them; every test that logs installs one, or a callsite it meets first is `never` in every thread.
#[cfg(test)]
#[derive(Clone, Default)]
pub struct CapturedLines(Arc<std::sync::Mutex<Vec<u8>>>);

#[cfg(test)]
impl CapturedLines {
    pub fn new() -> Self {
        Self::default()
    }

    // The lines go here until the guard drops, on this thread alone.
    pub fn install(&self) -> tracing::subscriber::DefaultGuard {
        let subscriber = tracing_subscriber::registry().with(Telemetry::json_lines(self.clone()));
        tracing::subscriber::set_default(subscriber)
    }

    pub fn lines(&self) -> String {
        let written = self.0.lock().unwrap().clone();
        String::from_utf8(written).unwrap()
    }
}

#[cfg(test)]
impl io::Write for CapturedLines {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
impl<'writer> MakeWriter<'writer> for CapturedLines {
    type Writer = Self;

    fn make_writer(&'writer self) -> Self::Writer {
        self.clone()
    }
}

// Sentry's share of the kept lines, told by each line's own level: an ERROR is a report, and an ERROR or a WARN a breadcrumb for the reports after it.
pub struct SentryReports {
    errors: ErrorLayer,
    breadcrumbs: BreadcrumbLayer,
}

impl SentryReports {
    pub fn new(errors: ErrorLayer, breadcrumbs: BreadcrumbLayer) -> Self {
        Self {
            errors,
            breadcrumbs,
        }
    }
}

impl<S> Layer<S> for SentryReports
where
    S: Subscriber + for<'span> LookupSpan<'span>,
{
    fn on_event(&self, event: &Event<'_>, context: Context<'_, S>) {
        let level = *event.metadata().level();
        if level == Level::ERROR {
            self.errors.on_event(event, context.clone());
        }

        if level <= Level::WARN {
            self.breadcrumbs.on_event(event, context);
        }
    }
}

// Sentry's sends, each bounded, so a slow Sentry holds no report open past `Telemetry::SEND`.
struct BoundedSends;

impl TransportFactory for BoundedSends {
    fn create_transport_with_options(&self, options: TransportOptions) -> Arc<dyn Transport> {
        let transport = ReqwestHttpTransportOptions::from(options);
        match reqwest::Client::builder().timeout(Telemetry::SEND).build() {
            Ok(client) => Arc::new(transport.with_client(client).build()),
            Err(_) => Arc::new(transport.build()),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    #[test]
    fn a_fault_right_after_a_question_with_no_line_is_written_and_reported() {
        let captured = CapturedLines::new();

        let reports = sentry::test::with_captured_events(|| {
            let _installed =
                tracing::subscriber::set_default(Telemetry::subscriber(captured.clone()));

            let asked = tracing::enabled!(Level::INFO);
            tracing::error!(
                operation = "roadmap.page.gallery",
                outcome = "fault",
                asked,
                "the store failed"
            );
        });

        let written: Vec<Value> = captured
            .lines()
            .lines()
            .map(|line| {
                let mut event: Value = serde_json::from_str(line).unwrap();
                event.as_object_mut().unwrap().remove("timestamp");
                event
            })
            .collect();
        assert_eq!(
            written,
            [json!({
                "level": "ERROR",
                "message": "the store failed",
                "operation": "roadmap.page.gallery",
                "outcome": "fault",
                "asked": true,
            })]
        );

        let reported: Vec<(sentry::Level, Option<String>)> =
            reports.into_iter().map(|report| (report.level, report.message)).collect();
        assert_eq!(
            reported,
            [(sentry::Level::Error, Some("the store failed".to_owned()))]
        );
    }

    #[test]
    fn a_dependencys_lines_go_nowhere_and_our_warning_is_told_with_the_fault_after_it() {
        let captured = CapturedLines::new();

        let reports = sentry::test::with_captured_events(|| {
            let _installed =
                tracing::subscriber::set_default(Telemetry::subscriber(captured.clone()));

            tracing::error!(target: "sqlx::query", "select title from steps");
            tracing::info!("the service serves");
            tracing::warn!("the store is slow");
            tracing::error!("the store failed");
        });

        let written: Vec<Value> = captured
            .lines()
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap()["message"].clone())
            .collect();
        assert_eq!(
            written,
            [
                "the service serves",
                "the store is slow",
                "the store failed"
            ]
        );

        let reported: Vec<(Option<String>, Vec<Option<String>>)> = reports
            .into_iter()
            .map(|report| {
                let before = report.breadcrumbs.into_iter().map(|breadcrumb| breadcrumb.message);
                (report.message, before.collect())
            })
            .collect();
        assert_eq!(
            reported,
            [(
                Some("the store failed".to_owned()),
                vec![Some("the store is slow".to_owned())]
            )]
        );
    }
}

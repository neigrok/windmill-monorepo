use std::io;
use std::panic::{self, Location};
use std::sync::Arc;
#[cfg(any(test, feature = "testing"))]
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use sentry::integrations::tracing::{BreadcrumbLayer, ErrorLayer};
use sentry::protocol::Context as ReportContext;
use sentry::transports::ReqwestHttpTransportOptions;
use sentry::types::Dsn;
use sentry::{ClientInitGuard, ClientOptions, Transport, TransportFactory, TransportOptions};
#[cfg(any(test, feature = "testing"))]
use tracing::Dispatch;
use tracing::subscriber::SetGlobalDefaultError;
#[cfg(any(test, feature = "testing"))]
use tracing::subscriber::{DefaultGuard, NoSubscriber};
use tracing::{Event, Level, Metadata, Subscriber};
use tracing_subscriber::Layer;
use tracing_subscriber::filter::{FilterFn, LevelFilter};
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::layer::{Context, SubscriberExt};
use tracing_subscriber::registry::LookupSpan;

use crate::environment::{VariableError, Variables};

// Where the process reports: Sentry, where a DSN is set, with the image's release and the deployment's name.
pub struct TelemetryConfig {
    dsn: Option<Dsn>,
    release: Option<String>,
    environment: Option<String>,
}

impl TelemetryConfig {
    pub fn new(variables: &Variables) -> Result<Self, VariableError> {
        let dsn = variables.optional("SENTRY_DSN")?.map(str::parse::<Dsn>).transpose();
        let release = variables.optional("SENTRY_RELEASE")?;
        let environment = variables.optional("SENTRY_ENVIRONMENT")?;

        Ok(Self {
            dsn: dsn.map_err(|_| VariableError::NotADsn("SENTRY_DSN".to_owned()))?,
            release: release.map(str::to_owned),
            environment: environment.map(str::to_owned),
        })
    }

    pub fn dsn(&self) -> Option<&Dsn> {
        self.dsn.as_ref()
    }

    pub fn release(&self) -> Option<&str> {
        self.release.as_deref()
    }

    pub fn environment(&self) -> Option<&str> {
        self.environment.as_deref()
    }
}

// JSON lines on stdout and errors to Sentry, no person's words, credential or client address a field of either.
pub struct Telemetry {
    sentry: ClientInitGuard,
}

tokio::task_local! {
    // The worker whose pass a task runs, by which the hook tells a panic in it.
    static WORKER: &'static str;
}

impl Telemetry {
    // Sentry is given this long to send what is queued as the service stops, and each report this long.
    pub const FLUSH: Duration = Duration::from_secs(2);
    pub const SEND: Duration = Duration::from_secs(2);

    // Where cargo keeps the sources of the crates it fetches, in every CARGO_HOME: a registry's, and a git checkout's.
    pub const FETCHED: [&str; 2] = ["/registry/src/", "/git/checkouts/"];

    pub fn start(config: &TelemetryConfig) -> Result<Self, SetGlobalDefaultError> {
        tracing::subscriber::set_global_default(Self::subscriber(io::stdout))?;

        let mut options = ClientOptions::new();
        options.dsn = config.dsn().cloned();
        options.release = config.release().map(|release| release.to_owned().into());
        options.environment = config.environment().map(|environment| environment.to_owned().into());
        options.shutdown_timeout = Self::FLUSH;
        options.transport = Some(Arc::new(BoundedSends));
        options.before_send = Some(Arc::new(|report| Some(Self::titled(report))));
        let sentry = sentry::init(options);
        if !sentry.is_enabled() {
            tracing::warn!("Sentry hears nothing: SENTRY_DSN is not set");
        }

        Self::tell_panics();
        Ok(Self { sentry })
    }

    pub fn tell_panics() {
        panic::set_hook(Box::new(|panic| Self::tell_panic(panic.location())));
    }

    // A panic is one ERROR line, which the ErrorLayer sends to Sentry as its one report: its place, never its message.
    pub fn tell_panic(place: Option<&Location<'_>>) {
        let location = match place {
            Some(place) => format!("{}:{}", place.file(), place.line()),
            None => "an unknown place".to_owned(),
        };

        match WORKER.try_with(|worker| *worker) {
            Ok(worker) => tracing::error!(location, "the {worker} worker panicked"),
            Err(_) => tracing::error!(location, "a thread panicked"),
        }
    }

    // Sentry's alerts match tags, and it gathers all reports with no message as one issue. So a line's operation and
    // outcome are tags of its report, and its title where the line has no message.
    pub fn titled(
        mut report: sentry::protocol::Event<'static>,
    ) -> sentry::protocol::Event<'static> {
        let Some(ReportContext::Other(fields)) = report.contexts.get("Rust Tracing Fields") else {
            return report;
        };

        let mut title = Vec::new();
        for field in ["operation", "outcome"] {
            if let Some(value) = fields.get(field).and_then(|value| value.as_str()) {
                report.tags.insert(field.to_owned(), value.to_owned());
                title.push(value);
            }
        }

        if report.message.is_none() && report.exception.is_empty() && !title.is_empty() {
            report.message = Some(title.join(" "));
        }
        report
    }

    // Work a panic in which is told by the worker's name.
    pub async fn named<T>(worker: &'static str, work: impl Future<Output = T>) -> T {
        WORKER.scope(worker, work).await
    }

    // Whose lines are kept is decided once, for every layer, so no layer holds a verdict of its own between a question and its line.
    pub fn subscriber<W>(writer: W) -> impl Subscriber + Send + Sync + use<W>
    where
        W: for<'writer> MakeWriter<'writer> + Send + Sync + 'static,
    {
        tracing_subscriber::registry()
            .with(Self::json_lines(writer))
            .with(SentryReports::new(
                ErrorLayer::new(),
                BreadcrumbLayer::new(),
            ))
            .with(Self::kept())
    }

    // The filter itself, for a test whose lines go where production's do not.
    pub fn kept() -> FilterFn {
        let kept: fn(&Metadata<'_>) -> bool = |line| Self::keeps(line.file(), *line.level());

        FilterFn::new(kept).with_max_level_hint(LevelFilter::INFO)
    }

    // Our own crates' lines, a product's among them, from INFO up. Every line of ours names its file, so one that names none is another's.
    pub fn keeps(file: Option<&str>, level: Level) -> bool {
        let ours = file.is_some_and(|file| !Self::FETCHED.iter().any(|kept| file.contains(kept)));

        ours && level <= Level::INFO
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

// The lines production keeps, as a test reads them.
#[cfg(any(test, feature = "testing"))]
#[derive(Clone, Default)]
pub struct CapturedLines(Arc<Mutex<Vec<u8>>>);

#[cfg(any(test, feature = "testing"))]
impl CapturedLines {
    pub fn new() -> Self {
        Self::default()
    }

    // This thread's lines go here while both stay, and those of an engine's thread that works for it.
    pub fn install(&self) -> (DefaultGuard, Dispatch) {
        let lines = Telemetry::json_lines(self.clone()).with_filter(Telemetry::kept());
        let capturing =
            tracing::subscriber::set_default(tracing_subscriber::registry().with(lines));

        // With one dispatcher alone, tracing caches a callsite another test's thread meets first as `never` for all.
        let idle = Dispatch::new(NoSubscriber::default());

        (capturing, idle)
    }

    pub fn lines(&self) -> String {
        let written = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        String::from_utf8_lossy(&written).into_owned()
    }
}

#[cfg(any(test, feature = "testing"))]
impl io::Write for CapturedLines {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let mut written = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        written.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(any(test, feature = "testing"))]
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
                operation = "garden.page.gallery",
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
                "operation": "garden.page.gallery",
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
    fn a_report_is_tagged_by_its_operation_and_titled_by_it_where_its_line_has_no_message() {
        let reports = sentry::test::with_captured_events(|| {
            let _installed =
                tracing::subscriber::set_default(Telemetry::subscriber(CapturedLines::new()));

            tracing::error!(operation = "garden.sweep", outcome = "stalled", waited = 60);
            tracing::error!(operation = "garden.page", "the store failed");
            tracing::error!("the garden did not open");
        });

        let titled: Vec<(Option<String>, Value)> = reports
            .into_iter()
            .map(Telemetry::titled)
            .map(|report| (report.message, json!(report.tags)))
            .collect();
        assert_eq!(
            titled,
            [
                (
                    Some("garden.sweep stalled".to_owned()),
                    json!({"operation": "garden.sweep", "outcome": "stalled"}),
                ),
                (
                    Some("the store failed".to_owned()),
                    json!({"operation": "garden.page"})
                ),
                (Some("the garden did not open".to_owned()), json!({})),
            ]
        );
    }

    #[test]
    fn our_warning_is_a_breadcrumb_of_the_fault_after_it_and_what_is_under_info_goes_nowhere() {
        let captured = CapturedLines::new();

        let reports = sentry::test::with_captured_events(|| {
            let _installed =
                tracing::subscriber::set_default(Telemetry::subscriber(captured.clone()));

            tracing::debug!("a bed is read");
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

    #[tokio::test]
    async fn a_panic_is_told_by_its_place_and_by_the_worker_whose_pass_it_ends() {
        let captured = CapturedLines::new();
        let _installed = captured.install();
        let place = Location::caller();

        Telemetry::named("watering", async { Telemetry::tell_panic(Some(place)) }).await;
        Telemetry::tell_panic(Some(place));

        let written: Vec<Value> = captured
            .lines()
            .lines()
            .map(|line| {
                let mut event: Value = serde_json::from_str(line).unwrap();
                event.as_object_mut().unwrap().remove("timestamp");
                event
            })
            .collect();
        let location = format!("{}:{}", place.file(), place.line());
        assert_eq!(
            written,
            [
                json!({"level": "ERROR", "message": "the watering worker panicked", "location": location}),
                json!({"level": "ERROR", "message": "a thread panicked", "location": location}),
            ]
        );
    }

    #[test]
    fn a_line_is_ours_by_its_file_as_an_image_s_build_names_it_and_one_of_no_file_is_not() {
        let registry = "/usr/local/cargo/registry/src/index.crates.io-1949cf8c6b5b557f";
        let sqlx = format!("{registry}/sqlx-core-0.9.0/src/logger.rs");
        let checkout = "/usr/local/cargo/git/checkouts/sqlx-0123456789abcdef/0123456/src/lib.rs";
        let files = [
            Some("crates/server/src/service.rs"),
            Some("/src/packages/service/crates/shell/src/running.rs"),
            Some("/src/packages/sync/crates/http/src/line.rs"),
            Some(&*sqlx),
            Some(checkout),
            None,
        ];

        let kept = files.map(|file| Telemetry::keeps(file, Level::INFO));
        let levels = [Level::ERROR, Level::WARN, Level::INFO, Level::DEBUG]
            .map(|level| Telemetry::keeps(Some("crates/server/src/service.rs"), level));

        assert_eq!(kept, [true, true, true, false, false, false]);
        assert_eq!(levels, [true, true, true, false]);
    }
}

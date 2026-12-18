use std::io;
use std::sync::Arc;
use std::time::Duration;

use sentry::integrations::tracing::{BreadcrumbLayer, ErrorLayer};
use sentry::transports::ReqwestHttpTransportOptions;
use sentry::{ClientInitGuard, ClientOptions, Transport, TransportFactory, TransportOptions};
use tracing::Subscriber;
use tracing_subscriber::Layer;
use tracing_subscriber::filter::{LevelFilter, Targets};
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::registry::LookupSpan;
use tracing_subscriber::util::SubscriberInitExt;

use crate::config::TelemetryConfig;

// JSON lines on stdout and errors to Sentry, no roadmap text, credential or client address a field of either (§12).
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

    pub fn start(config: &TelemetryConfig) -> Self {
        let kept = Targets::new().with_targets(Self::CRATES.map(|name| (name, LevelFilter::INFO)));
        let reported =
            Targets::new().with_targets(Self::CRATES.map(|name| (name, LevelFilter::ERROR)));
        let breadcrumbs =
            Targets::new().with_targets(Self::CRATES.map(|name| (name, LevelFilter::WARN)));
        tracing_subscriber::registry()
            .with(Self::json_lines(io::stdout).with_filter(kept))
            .with(ErrorLayer::new().with_filter(reported))
            .with(BreadcrumbLayer::new().with_filter(breadcrumbs))
            .init();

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

        Self { sentry }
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

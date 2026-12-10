use crate::{Config, Pace};
use analytics_domain::{Alert, AlertId, Change, Source};
use analytics_storage::StoreError;
use sentry::integrations::backtrace::current_stacktrace;
use sentry::integrations::tracing::LogLayer;
use sentry::protocol::{
    Event, Exception, Mechanism, MonitorCheckIn, MonitorCheckInStatus, MonitorConfig,
    MonitorIntervalUnit, MonitorSchedule,
};
use sentry::transports::ReqwestHttpTransportOptions;
use sentry::{
    ClientInitGuard, ClientOptions, Envelope, Level, Transport, TransportFactory, TransportOptions,
};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};
use tracing::Subscriber;
use tracing_subscriber::Layer;
use tracing_subscriber::filter::filter_fn;
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::prelude::*;
use tracing_subscriber::registry::LookupSpan;

// Only the service's own lines are written: a dependency's could carry a URL or a secret (§11).
pub const SERVICE_CRATES: [&str; 6] = [
    "analytics",
    "analytics_domain",
    "analytics_service",
    "analytics_sources",
    "analytics_storage",
    "analytics_telegram",
];

pub const MONITOR_SLUG: &str = "analytics-cycle";
// Minutes past an expected check-in before Sentry calls it missed: room for a deploy's replacement or a lock retaken.
const CHECKIN_MARGIN_MINUTES: u64 = 2;
// Bounds only a check-in left in progress, which this service never sends; Sentry's floor.
const MAX_RUNTIME_MINUTES: u64 = 1;
// Sentry hears of a failure at once, then at most once an hour while it lasts, so one lasting failure spends one event an
// hour of the error quota.
const REPORT_EVERY: Duration = Duration::from_secs(60 * 60);
// Docker kills 10 s after SIGTERM: the last flush waits 1 s and a send in flight gives up after 2 s.
const SENTRY_FLUSH: Duration = Duration::from_secs(1);
const SENTRY_SEND: Duration = Duration::from_secs(2);

// A failure Sentry hears of, with the label that tells its Issues apart besides the cause: the door a failure of the
// service's own database answered to, the source a reading failed for, or what a Telegram refusal stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Failure {
    ConfigLoad,
    StoreConnect(Door),
    StoreMigrate,
    StoreLock,
    StoreRead(Door),
    StoreRecord(Door),
    StoreRetain,
    HealthWrite,
    ServiceStop,
    SourceRead(Source),
    SinkTelegram(Scope),
    SinkUnsent,
    ReportMake,
}

impl Failure {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ConfigLoad => "config.load",
            Self::StoreConnect(_) => "store.connect",
            Self::StoreMigrate => "store.migrate",
            Self::StoreLock => "store.lock",
            Self::StoreRead(_) => "store.read",
            Self::StoreRecord(_) => "store.record",
            Self::StoreRetain => "store.retain",
            Self::HealthWrite => "health.write",
            Self::ServiceStop => "service.stop",
            Self::SourceRead(_) => "source.read",
            Self::SinkTelegram(_) => "sink.telegram",
            Self::SinkUnsent => "sink.unsent",
            Self::ReportMake => "report.make",
        }
    }

    // The door a failure of the service's own database answered to: the migration, the lock and retention answer to
    // the service's own clock, as the report's clock does.
    pub fn door(self) -> Option<Door> {
        match self {
            Self::StoreConnect(door) | Self::StoreRead(door) | Self::StoreRecord(door) => {
                Some(door)
            }
            Self::StoreMigrate | Self::StoreLock | Self::StoreRetain | Self::ReportMake => {
                Some(Door::Clock)
            }
            _ => None,
        }
    }

    // The tag, by its name, that tells this failure's Issues apart besides its cause.
    fn label(self) -> Option<(&'static str, &'static str)> {
        match self {
            Self::SourceRead(source) => Some(("source", source.as_str())),
            Self::SinkTelegram(scope) => Some(("scope", scope.as_str())),
            _ => self.door().map(|door| ("door", door.as_str())),
        }
    }
}

// What a Telegram refusal stopped (spec §6.2, §8): every send, one message, or the poll for presses.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Scope {
    Sink,
    Message,
    Poll,
}

impl Scope {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Sink => "sink",
            Self::Message => "message",
            Self::Poll => "poll",
        }
    }
}

// What a write answers to (spec §11): a source's reading, the owner's press in Telegram, or the service's own clock. A
// message names the door that woke the sender's pass: an evaluation's change, an acknowledgement, or its own clock (a
// repeat due, a backoff ended, its cycle, a lock taken).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Door {
    Poll,
    Telegram,
    Clock,
}

impl Door {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Poll => "poll",
            Self::Telegram => "telegram",
            Self::Clock => "clock",
        }
    }
}

// The line of an alert that opened (`None`) or changed: rose, fell, or resolved for `reason`. A change that held the
// alert's severity has none.
pub fn alert_line(
    door: Door,
    id: AlertId,
    alert: &Alert,
    change: Option<Change>,
    reason: Option<&str>,
) {
    let (operation, severity) = match change {
        None => ("alert.open", alert.severity()),
        Some(Change::Rose) => ("alert.escalate", alert.severity()),
        Some(Change::Fell) => ("alert.fall", alert.severity()),
        Some(Change::Resolved) => ("alert.resolve", alert.peak),
        Some(Change::Held | Change::Unchanged) => return,
    };
    tracing::info!(
        operation,
        product = "analytics",
        door = door.as_str(),
        alert = id.0,
        rule = alert.rule.as_str(),
        metric = alert.subject.key(),
        subject = alert.subject.subject(),
        severity = severity.as_str(),
        reason,
        "{operation}"
    );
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

pub fn is_service_target(target: &str) -> bool {
    SERVICE_CRATES.iter().any(|name| {
        target
            .strip_prefix(name)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with("::"))
    })
}

// The service's own lines at INFO go to `writer` as JSON and to Sentry Logs; failures and panics to Sentry Issues.
pub fn start<W>(config: &Config, writer: W) -> ClientInitGuard
where
    W: for<'writer> MakeWriter<'writer> + Send + Sync + 'static,
{
    tracing_subscriber::registry()
        .with(filter_fn(|metadata| {
            *metadata.level() <= tracing::Level::INFO && is_service_target(metadata.target())
        }))
        .with(json_lines(writer))
        .with(LogLayer::new())
        .init();
    let mut options = ClientOptions::new();
    if let Some(sentry) = &config.sentry {
        options.dsn = Some(sentry.dsn.clone());
        options.environment = Some(sentry.environment.clone().into());
    }
    options.release = config.release.clone().map(Into::into);
    options.in_app_include = SERVICE_CRATES.to_vec();
    options.shutdown_timeout = SENTRY_FLUSH;
    options.transport = Some(Arc::new(BoundedSends));
    let sentry = sentry::init(options);
    report_panics();
    sentry
}

struct BoundedSends;

impl TransportFactory for BoundedSends {
    fn create_transport_with_options(&self, options: TransportOptions) -> Arc<dyn Transport> {
        let client = reqwest::Client::builder()
            .timeout(SENTRY_SEND)
            .build()
            .expect("the HTTP client for Sentry starts with the TLS the image carries");
        Arc::new(
            ReqwestHttpTransportOptions::from(options)
                .with_client(client)
                .build(),
        )
    }
}

// When each failure was last reported to Sentry, by its operation, its label and its cause; a change waiting unsent by
// its operation alone, since it is one condition whatever refused it.
#[derive(Default)]
pub struct Cadence {
    reported: HashMap<(Failure, String), Instant>,
}

impl Cadence {
    // Whether a report of `failure` with `cause` is due at `now`: one not reported in the last hour is, and then counts as
    // reported.
    pub fn due(&mut self, failure: Failure, cause: &str, now: Instant) -> bool {
        let cause = match failure {
            Failure::SinkUnsent => "",
            _ => cause,
        };
        let key = (failure, cause.to_owned());
        let due = self
            .reported
            .get(&key)
            .is_none_or(|last| now.saturating_duration_since(*last) >= REPORT_EVERY);
        if due {
            self.reported.insert(key, now);
        }
        due
    }
}

// Writes the failure's line every time, with its door when it has one, and reports it to Sentry when its cadence says a
// report is due.
pub fn report_failure(failure: Failure, cause: &str) {
    let operation = failure.as_str();
    let sentry_event_id = report(failure, cause, &[]);
    tracing::error!(
        operation,
        product = "analytics",
        door = failure.door().map(Door::as_str),
        cause,
        sentry_event_id,
        "{operation} failed"
    );
}

// A failure of the service's own database (spec §11), written and reported with the door it answered to: the source a
// reading or an evaluation served, `what` a load loaded, and an outcome of `failed`, or `unknown` for a write cut off
// that may have landed.
pub fn store_failed(
    failure: Failure,
    error: StoreError,
    outcome: &'static str,
    what: Option<&'static str>,
    source: Option<Source>,
    started: Instant,
) {
    let operation = failure.as_str();
    let cause = error.cause();
    let source = source.map(Source::as_str);
    let mut tags = Vec::new();
    tags.extend(what.map(|what| ("what", what)));
    tags.extend(source.map(|source| ("source", source)));
    let sentry_event_id = report(failure, cause, &tags);
    tracing::error!(
        operation,
        product = "analytics",
        door = failure.door().map(Door::as_str),
        source,
        what,
        outcome,
        cause,
        duration_ms = started.elapsed().as_millis() as u64,
        sentry_event_id,
        "{operation} {outcome}"
    );
}

// Rows of `what`, alerts or reports, this build cannot read, which a load answering to `door` left out (spec §11): the
// line each time, the report at once and then hourly.
pub fn undecodable(door: Door, what: &'static str, rows: usize) {
    if rows == 0 {
        return;
    }
    let failure = Failure::StoreRead(door);
    let sentry_event_id = report(failure, "decode", &[("what", what)]);
    tracing::warn!(
        operation = failure.as_str(),
        product = "analytics",
        door = door.as_str(),
        what,
        outcome = "partial",
        cause = "decode",
        undecodable = rows,
        sentry_event_id,
        "store.read partial"
    );
}

// Reports the failure to Sentry at once, then at most once an hour for each key `Cadence` keeps, tagged with its
// operation, its label, its cause and `tags`; the event's id when this call sent one.
pub fn report(failure: Failure, cause: &str, tags: &[(&str, &str)]) -> Option<String> {
    static CADENCE: LazyLock<Mutex<Cadence>> = LazyLock::new(Mutex::default);
    let due =
        CADENCE
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .due(failure, cause, Instant::now());
    let operation = failure.as_str();
    let label = failure.label();
    due.then(|| {
        sentry::with_scope(
            |scope| {
                scope.set_tag("operation", operation);
                scope.set_tag("cause", cause);
                for (name, value) in label.iter().chain(tags) {
                    scope.set_tag(name, value);
                }
                let fingerprint = match (failure, label) {
                    (Failure::SinkUnsent, _) => vec![operation],
                    (_, Some((_, value))) => vec![operation, value, cause],
                    (_, None) => vec![operation, cause],
                };
                scope.set_fingerprint(Some(&fingerprint));
            },
            || sentry::capture_message(operation, Level::Error),
        )
    })
    .filter(|event_id| !event_id.is_nil())
    .map(|event_id| event_id.simple().to_string())
}

pub fn check_in() {
    let Some(client) = sentry::Hub::current().client() else {
        return;
    };
    let check_in = MonitorCheckIn {
        check_in_id: sentry::types::random_uuid(),
        monitor_slug: MONITOR_SLUG.to_owned(),
        status: MonitorCheckInStatus::Ok,
        environment: client
            .options()
            .environment
            .as_ref()
            .map(|environment| environment.to_string()),
        duration: None,
        monitor_config: Some(MonitorConfig {
            schedule: MonitorSchedule::Interval {
                value: Pace::PRODUCTION.cycle.as_secs() / 60,
                unit: MonitorIntervalUnit::Minute,
            },
            checkin_margin: Some(CHECKIN_MARGIN_MINUTES),
            max_runtime: Some(MAX_RUNTIME_MINUTES),
            timezone: None,
            failure_issue_threshold: None,
            recovery_threshold: None,
        }),
    };
    client.send_envelope(Envelope::from(check_in));
}

// A panic's place and stack, never its message: a message can hold a request's URL, and a Telegram URL its bot token.
pub fn report_panics() {
    std::panic::set_hook(Box::new(|panic| {
        let location = panic.location().map_or_else(
            || "unknown".to_owned(),
            |at| format!("{}:{}", at.file(), at.line()),
        );
        let stacktrace = current_stacktrace().map(|mut stack| {
            if let Some(hook) = stack.frames.iter().rposition(|frame| {
                frame
                    .function
                    .as_deref()
                    .is_some_and(|function| function.starts_with("std::panicking::"))
            }) {
                stack.frames.truncate(hook);
            }
            stack
        });
        let event_id = sentry::capture_event(Event {
            level: Level::Error,
            tags: [("operation".to_owned(), "service.panic".to_owned())].into(),
            exception: vec![Exception {
                ty: "panic".to_owned(),
                value: Some(format!("panicked at {location}")),
                stacktrace,
                mechanism: Some(Mechanism {
                    ty: "panic".to_owned(),
                    handled: Some(false),
                    ..Default::default()
                }),
                ..Default::default()
            }]
            .into(),
            ..Default::default()
        });
        let sentry_event_id = (!event_id.is_nil()).then(|| event_id.simple().to_string());
        tracing::error!(
            operation = "service.panic",
            product = "analytics",
            location,
            sentry_event_id,
            "panicked"
        );
    }));
}

#[cfg(test)]
mod tests {
    use super::is_service_target;

    #[test]
    fn only_the_service_crates_and_their_modules_are_logged() {
        let admitted = [
            "analytics",
            "analytics_service::database",
            "analytics_sources::ai",
            "analytics_storage",
            "analytics_telegram::poll",
        ];
        let refused = [
            "analyticsfoo",
            "analytics_extra_dep",
            "analytics_telegramx::send",
            "reqwest::connect",
            "sqlx::query",
            "",
        ];
        assert_eq!(admitted.map(is_service_target), [true; 5]);
        assert_eq!(refused.map(is_service_target), [false; 6]);
    }
}

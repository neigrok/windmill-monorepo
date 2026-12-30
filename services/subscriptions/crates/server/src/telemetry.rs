use std::collections::HashMap;
use std::io;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use domain::Environment;
use sentry::integrations::backtrace::current_stacktrace;
use sentry::integrations::tracing::LogLayer;
use sentry::protocol::{
    Event, Exception, Mechanism, MonitorCheckIn, MonitorCheckInStatus, MonitorConfig,
    MonitorIntervalUnit, MonitorSchedule,
};
use sentry::transports::ReqwestHttpTransportOptions;
use sentry::{
    ClientInitGuard, ClientOptions, Envelope, Transport, TransportFactory, TransportOptions,
};
use tracing::Subscriber;
use tracing_subscriber::Layer;
use tracing_subscriber::filter::{LevelFilter, Targets};
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::prelude::*;
use tracing_subscriber::registry::LookupSpan;
use uuid::Uuid;

use crate::config::Config;

// Every crate of the workspace and the binary: their frames are the service's own in a Sentry
// stack, and their lines are the ones sent to Sentry Logs.
pub const SERVICE_CRATES: [&str; 6] = [
    "app_store",
    "domain",
    "play_store",
    "server",
    "storage",
    "subscriptions",
];

// Docker kills 10 s after SIGTERM. Sentry's last flush waits 1 s, then the send it is in finishes
// within its 2 s, so shutdown spends at most 3 s on Sentry, whatever the ingest does.
const SENTRY_FLUSH: Duration = Duration::from_secs(1);
const SENTRY_SEND: Duration = Duration::from_secs(2);

// One JSON object per line: its fields on top and, inside a request, the request's span as `span`.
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

// Stdout takes lines from WINDMILL_LOG_LEVEL; Sentry Logs, the service's own from SENTRY_LOG_LEVEL. No line
// of sqlx's below `warn` reaches either: those carry the server's raw text, such as a notice or an error.
// That bound filters every layer at once. As a filter of one layer it would also swallow the line after
// any sqlx line it turned away, because sqlx asks whether a line is wanted and then never writes it.
pub fn start(config: &Config) -> ClientInitGuard {
    let quiet_sqlx = Targets::new()
        .with_default(LevelFilter::TRACE)
        .with_target("sqlx", LevelFilter::WARN);
    let own_lines =
        Targets::new().with_targets(SERVICE_CRATES.map(|name| (name, config.sentry_log_level)));
    tracing_subscriber::registry()
        .with(quiet_sqlx)
        .with(json_lines(io::stdout).with_filter(config.log_level))
        .with(LogLayer::new().with_filter(own_lines))
        .init();

    let mut options = ClientOptions::new();
    options.dsn = config.sentry_dsn.clone();
    options.environment = Some(config.environment.clone().into());
    options.release = config.release.clone().map(Into::into);
    options.in_app_include = SERVICE_CRATES.to_vec();
    options.shutdown_timeout = SENTRY_FLUSH;
    options.transport = Some(Arc::new(BoundedSends));
    let sentry = sentry::init(options);
    if !sentry.is_enabled() {
        tracing::warn!("sentry disabled: SENTRY_DSN is not set");
    }
    report_panics();
    sentry
}

// Sentry's own transport, with a client that gives up on a send after SENTRY_SEND.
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

// An unexpected failure of a named operation (spec §10), and the one line naming the operation and its code.
pub fn report_failure(operation: &'static str, code: &'static str, sqlstate: Option<&str>) {
    let sentry_event_id = report(sentry::Level::Error, operation, code, sqlstate);
    tracing::error!(
        operation,
        code,
        sqlstate,
        sentry_event_id,
        "{operation} failed"
    );
}

// What one Issue gathers, and so what `Throttle` counts by: an operation, the code it met and, for work done in one
// store environment, that environment, so production's failures and sandbox's are two Issues.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Issue {
    operation: &'static str,
    code: &'static str,
    store_environment: Option<Environment>,
}

impl Issue {
    // Reports at `level`, answering the event's id for the caller's own line, absent while Sentry is off. No message
    // travels: a failure's text can quote what it was handed. Extras are bounded metadata, such as counts or ages,
    // never identifiers or payloads. Sentry's own `environment` is the deployment's, so the store's is its own tag.
    fn report(
        self,
        level: sentry::Level,
        sqlstate: Option<&str>,
        extras: &[(&'static str, sentry::protocol::Value)],
    ) -> Option<String> {
        let Issue {
            operation,
            code,
            store_environment,
        } = self;
        let event_id = sentry::with_scope(
            |scope| {
                scope.set_tag("operation", operation);
                scope.set_tag("code", code);
                if let Some(environment) = store_environment {
                    scope.set_tag("store_environment", environment.name());
                }
                if let Some(sqlstate) = sqlstate {
                    scope.set_tag("sqlstate", sqlstate);
                }
                for (key, value) in extras {
                    scope.set_extra(key, value.clone());
                }
                match store_environment {
                    Some(environment) => {
                        scope.set_fingerprint(Some(&[operation, code, environment.name()]))
                    }
                    None => scope.set_fingerprint(Some(&[operation, code])),
                }
            },
            || sentry::capture_message(operation, level),
        );
        (!event_id.is_nil()).then(|| event_id.simple().to_string())
    }
}

// One Issue per operation and code, at `level`.
pub fn report(
    level: sentry::Level,
    operation: &'static str,
    code: &'static str,
    sqlstate: Option<&str>,
) -> Option<String> {
    report_in(None, level, operation, code, sqlstate)
}

// One Issue per operation, code and store environment, for work done in one environment.
pub fn report_in(
    store_environment: Option<Environment>,
    level: sentry::Level,
    operation: &'static str,
    code: &'static str,
    sqlstate: Option<&str>,
) -> Option<String> {
    let issue = Issue {
        operation,
        code,
        store_environment,
    };
    issue.report(level, sqlstate, &[])
}

// At most one report of each Issue per interval: what something outside the service can make happen as often as it
// likes, such as a store's refused statement, reaches Sentry without spending its quota.
pub struct Throttle {
    every: Duration,
    last_reported: Mutex<HashMap<Issue, Instant>>,
}

impl Throttle {
    pub fn every(interval: Duration) -> Throttle {
        Throttle {
            every: interval,
            last_reported: Mutex::new(HashMap::new()),
        }
    }

    // Reports as `report` does, unless the same operation and code was reported within the interval.
    pub fn report(
        &self,
        level: sentry::Level,
        operation: &'static str,
        code: &'static str,
        sqlstate: Option<&str>,
    ) -> Option<String> {
        self.report_in(None, level, operation, code, sqlstate)
    }

    // Reports as `report_in` does, unless the same operation, code and store environment was reported within the
    // interval.
    pub fn report_in(
        &self,
        store_environment: Option<Environment>,
        level: sentry::Level,
        operation: &'static str,
        code: &'static str,
        sqlstate: Option<&str>,
    ) -> Option<String> {
        let issue = Issue {
            operation,
            code,
            store_environment,
        };
        self.try_report(issue, level, sqlstate, &[]).flatten()
    }

    // Reports with bounded extra metadata when due, returning `Some(sentry_event_id)` on a due trigger
    // (where the inner `Option` is `None` while Sentry is off) and `None` while throttled.
    pub fn try_report_with_extras(
        &self,
        level: sentry::Level,
        operation: &'static str,
        code: &'static str,
        sqlstate: Option<&str>,
        extras: &[(&'static str, sentry::protocol::Value)],
    ) -> Option<Option<String>> {
        let issue = Issue {
            operation,
            code,
            store_environment: None,
        };
        self.try_report(issue, level, sqlstate, extras)
    }

    fn try_report(
        &self,
        issue: Issue,
        level: sentry::Level,
        sqlstate: Option<&str>,
        extras: &[(&'static str, sentry::protocol::Value)],
    ) -> Option<Option<String>> {
        let now = Instant::now();
        let due = {
            let mut last_reported = self
                .last_reported
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let due = last_reported
                .get(&issue)
                .is_none_or(|last| now.duration_since(*last) >= self.every);
            if due {
                last_reported.insert(issue, now);
            }
            due
        };
        due.then(|| issue.report(level, sqlstate, extras))
    }
}

// Watches a periodic job with a Sentry Cron Monitor check-in: emits `InProgress` on start and `Ok` or `Error` on
// finish (or `Error` on drop if the pass unwinds without finishing).
pub struct MonitorCheckInGuard {
    check_in_id: Uuid,
    monitor_slug: &'static str,
    started: Instant,
    monitor_config: MonitorConfig,
    finished: bool,
}

pub fn start_monitor_check_in(
    monitor_slug: &'static str,
    interval_minutes: u64,
) -> MonitorCheckInGuard {
    let check_in_id = Uuid::new_v4();
    let monitor_config = MonitorConfig {
        schedule: MonitorSchedule::Interval {
            value: interval_minutes.max(1),
            unit: MonitorIntervalUnit::Minute,
        },
        checkin_margin: Some(10),
        max_runtime: Some(30),
        timezone: None,
        failure_issue_threshold: None,
        recovery_threshold: None,
    };
    send_monitor_check_in(
        check_in_id,
        monitor_slug,
        MonitorCheckInStatus::InProgress,
        None,
        &monitor_config,
    );
    MonitorCheckInGuard {
        check_in_id,
        monitor_slug,
        started: Instant::now(),
        monitor_config,
        finished: false,
    }
}

impl MonitorCheckInGuard {
    pub fn finish(mut self, ok: bool) {
        self.finished = true;
        let status = if ok {
            MonitorCheckInStatus::Ok
        } else {
            MonitorCheckInStatus::Error
        };
        send_monitor_check_in(
            self.check_in_id,
            self.monitor_slug,
            status,
            Some(self.started.elapsed()),
            &self.monitor_config,
        );
    }
}

impl Drop for MonitorCheckInGuard {
    fn drop(&mut self) {
        if !self.finished {
            send_monitor_check_in(
                self.check_in_id,
                self.monitor_slug,
                MonitorCheckInStatus::Error,
                Some(self.started.elapsed()),
                &self.monitor_config,
            );
        }
    }
}

fn send_monitor_check_in(
    check_in_id: Uuid,
    monitor_slug: &'static str,
    status: MonitorCheckInStatus,
    duration: Option<Duration>,
    monitor_config: &MonitorConfig,
) {
    let Some(client) = sentry::Hub::current().client() else {
        return;
    };
    let environment = client
        .options()
        .environment
        .as_ref()
        .map(|environment| environment.to_string());
    let check_in = MonitorCheckIn {
        check_in_id,
        monitor_slug: monitor_slug.to_owned(),
        status,
        environment,
        duration: duration.map(|elapsed| elapsed.as_secs_f64()),
        monitor_config: Some(monitor_config.clone()),
    };
    client.send_envelope(Envelope::from(check_in));
}

// The other source of Issues: location and stack, never the message, which may hold anything.
pub fn report_panics() {
    std::panic::set_hook(Box::new(|panic| {
        let location = panic.location().map_or_else(
            || "unknown".to_owned(),
            |at| format!("{}:{}", at.file(), at.line()),
        );
        // The newest frames are this hook's, under std::panicking; the panicking code is below.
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
            level: sentry::Level::Error,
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
        tracing::error!(location, sentry_event_id, "panic");
    }));
}

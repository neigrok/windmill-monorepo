use std::collections::HashMap;
use std::hash::Hash;
use std::io;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use sentry::integrations::backtrace::current_stacktrace;
use sentry::integrations::tracing::LogLayer;
use sentry::protocol::{Event, Exception, Mechanism};
use sentry::transports::ReqwestHttpTransportOptions;
use sentry::{ClientInitGuard, ClientOptions, Transport, TransportFactory, TransportOptions};
use tracing::Subscriber;
use tracing_subscriber::Layer;
use tracing_subscriber::filter::{LevelFilter, Targets};
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::prelude::*;
use tracing_subscriber::registry::LookupSpan;

use crate::config::Config;
use ai_domain::{CallState, LedgerEvent, StaticCode};

pub const SERVICE_CRATES: [&str; 5] = [
    "ai_providers",
    "ai_domain",
    "ai_server",
    "ai_storage",
    "windmill_ai",
];

const SENTRY_FLUSH: Duration = Duration::from_secs(1);
const SENTRY_SEND: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LedgerOperation {
    AcquireLock,
    Admit,
    Allowance,
    Call,
    Calls,
    Close,
    Connect,
    Correct,
    Dispatch,
    DrainEvents,
    ExtendLive,
    Fund,
    Fuse,
    Lifecycle,
    Lock,
    Lookup,
    Prepare,
    Principal,
    Reopen,
    Settle,
    Shared,
    Sweep,
    Withdraw,
}

impl LedgerOperation {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AcquireLock => "ledger.acquire_lock",
            Self::Admit => "ledger.admit",
            Self::Allowance => "ledger.allowance",
            Self::Call => "ledger.call",
            Self::Calls => "ledger.calls",
            Self::Close => "ledger.close",
            Self::Connect => "ledger.connect",
            Self::Correct => "ledger.correct",
            Self::Dispatch => "ledger.dispatch",
            Self::DrainEvents => "ledger.drain_events",
            Self::ExtendLive => "ledger.extend_live",
            Self::Fund => "ledger.fund",
            Self::Fuse => "ledger.fuse",
            Self::Lifecycle => "ledger.lifecycle",
            Self::Lock => "ledger.lock",
            Self::Lookup => "ledger.lookup",
            Self::Prepare => "ledger.prepare",
            Self::Principal => "ledger.principal",
            Self::Reopen => "ledger.reopen",
            Self::Settle => "ledger.settle",
            Self::Shared => "ledger.shared",
            Self::Sweep => "ledger.sweep",
            Self::Withdraw => "ledger.withdraw",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Failure {
    Ledger(LedgerOperation),
    SweepEnd,
    ProviderCount,
    ProviderText,
    ProviderTranscription,
    GrantOwner,
    InstallationBind,
    PolicyLoad,
    ListenerPublicBind,
    ListenerInternalBind,
}

impl Failure {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ledger(operation) => operation.as_str(),
            Self::SweepEnd => "sweep.end",
            Self::ProviderCount => "provider.count",
            Self::ProviderText => "provider.text",
            Self::ProviderTranscription => "provider.transcription",
            Self::GrantOwner => "grant.owner",
            Self::InstallationBind => "installation.bind",
            Self::PolicyLoad => "policy.load",
            Self::ListenerPublicBind => "listener.public_bind",
            Self::ListenerInternalBind => "listener.internal_bind",
        }
    }
}

impl From<LedgerOperation> for Failure {
    fn from(operation: LedgerOperation) -> Self {
        Self::Ledger(operation)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Warning {
    ProviderFuse,
    ProviderFailing,
    BudgetThreshold,
    BackgroundHour,
}

impl Warning {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ProviderFuse => "provider.fuse",
            Self::ProviderFailing => "provider.failing",
            Self::BudgetThreshold => "budget.threshold",
            Self::BackgroundHour => "background.hour",
        }
    }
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

pub fn start(config: &Config) -> ClientInitGuard {
    let quiet_sqlx = Targets::new()
        .with_default(LevelFilter::OFF)
        .with_targets(SERVICE_CRATES.map(|name| (name, LevelFilter::TRACE)));
    let own_lines =
        Targets::new().with_targets(SERVICE_CRATES.map(|name| (name, config.sentry_log_level)));
    tracing_subscriber::registry()
        .with(quiet_sqlx)
        .with(json_lines(io::stdout).with_filter(config.log_level))
        .with(LogLayer::new().with_filter(own_lines))
        .init();

    let mut options = ClientOptions::new();
    options.dsn = config.sentry_dsn.clone();
    options.environment = Some(config.environment.label().into());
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

struct BoundedReports<K = &'static str> {
    interval: Duration,
    last: Mutex<HashMap<K, Instant>>,
}

impl<K: Eq + Hash> BoundedReports<K> {
    fn new(interval: Duration) -> Self {
        Self {
            interval,
            last: Mutex::new(HashMap::new()),
        }
    }

    fn admit(&self, key: K, now: Instant) -> bool {
        let mut last = self.last.lock().unwrap_or_else(|error| error.into_inner());
        if last
            .get(&key)
            .is_some_and(|previous| now.saturating_duration_since(*previous) < self.interval)
        {
            return false;
        }
        last.insert(key, now);
        true
    }
}

pub fn report_failure(failure: impl Into<Failure>, code: &'static str, cause: Option<&str>) {
    static STORAGE: LazyLock<BoundedReports<(Failure, &'static str, Option<String>)>> =
        LazyLock::new(|| BoundedReports::new(crate::config::DATABASE_REPORT_INTERVAL));
    let failure = failure.into();
    let operation = failure.as_str();
    if (matches!(failure, Failure::Ledger(_) | Failure::SweepEnd)
        || code == StaticCode::AccountingUnavailable.as_str())
        && !STORAGE.admit((failure, code, cause.map(str::to_owned)), Instant::now())
    {
        tracing::error!(operation, code, cause, "{operation} failed");
        return;
    }
    let event_id = sentry::with_scope(
        |scope| {
            scope.set_tag("operation", operation);
            scope.set_tag("code", code);
            if let Some(cause) = cause {
                scope.set_tag("cause", cause);
            }
            let fingerprint = [operation, code]
                .into_iter()
                .chain(cause)
                .collect::<Vec<_>>();
            scope.set_fingerprint(Some(&fingerprint));
        },
        || sentry::capture_message(operation, sentry::Level::Error),
    );
    let sentry_event_id = (!event_id.is_nil()).then(|| event_id.simple().to_string());
    tracing::error!(
        operation,
        code,
        cause,
        sentry_event_id,
        "{operation} failed"
    );
}

pub fn report_call_failure(
    failure: LedgerOperation,
    code: &'static str,
    cause: Option<&str>,
    id: i64,
) {
    static CALLS: LazyLock<BoundedReports<(LedgerOperation, &'static str, Option<String>)>> =
        LazyLock::new(|| BoundedReports::new(crate::config::DATABASE_REPORT_INTERVAL));
    let operation = failure.as_str();
    let event_id = CALLS
        .admit((failure, code, cause.map(str::to_owned)), Instant::now())
        .then(|| {
            sentry::with_scope(
                |scope| {
                    scope.set_tag("operation", operation);
                    scope.set_tag("code", code);
                    if let Some(cause) = cause {
                        scope.set_tag("cause", cause);
                    }
                    scope.set_tag("id", id.to_string());
                    let fingerprint = [operation, code]
                        .into_iter()
                        .chain(cause)
                        .collect::<Vec<_>>();
                    scope.set_fingerprint(Some(&fingerprint));
                },
                || sentry::capture_message(operation, sentry::Level::Error),
            )
        });
    let sentry_event_id = event_id
        .filter(|event_id| !event_id.is_nil())
        .map(|event_id| event_id.simple().to_string());
    tracing::error!(
        operation,
        product = "ai",
        door = "public",
        id,
        code,
        cause,
        sentry_event_id,
        "{operation} failed"
    );
}

pub fn report_fuse(provider: ai_domain::Provider) {
    static OPEN: LazyLock<BoundedReports> =
        LazyLock::new(|| BoundedReports::new(crate::config::FUSE_REPORT_INTERVAL));
    if !OPEN.admit(provider.as_str(), Instant::now()) {
        return;
    }
    let operation = Warning::ProviderFuse.as_str();
    sentry::with_scope(
        |scope| {
            scope.set_tag("provider", provider.as_str());
            scope.set_fingerprint(Some(&[operation, provider.as_str()]));
        },
        || sentry::capture_message(operation, sentry::Level::Warning),
    );
    tracing::warn!(
        operation,
        provider = provider.as_str(),
        "the provider's fuse is open"
    );
}

pub fn report_background_hour() {
    static HOURLY: LazyLock<BoundedReports> =
        LazyLock::new(|| BoundedReports::new(crate::config::BACKGROUND_HOUR_REPORT_INTERVAL));
    let operation = Warning::BackgroundHour.as_str();
    if !HOURLY.admit(operation, Instant::now()) {
        return;
    }
    sentry::with_scope(
        |scope| scope.set_fingerprint(Some(&[operation])),
        || sentry::capture_message(operation, sentry::Level::Warning),
    );
    tracing::warn!(operation, "background work reached its hourly ceiling");
}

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

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WentAway {
    Closed,
    Unread,
    Unanswered,
    Quiet,
}

impl WentAway {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Closed => "closed",
            Self::Unread => "unread",
            Self::Unanswered => "unanswered",
            Self::Quiet => "quiet",
        }
    }
}

pub struct CallSignal {
    pub operation: &'static str,
    pub started: std::time::Instant,
    pub http_status: Option<u16>,
    pub failure_kind: Option<ai_providers::FailureKind>,
    pub refusal: Option<ai_providers::RefusalReason>,
    pub tool_fault: Option<ai_providers::ToolFault>,
    pub stream_fault: Option<ai_providers::StreamFault>,
    pub usage: Option<ai_domain::TokenUsage>,
    pub went_away: Option<WentAway>,
    pub late_frames: Option<tokio::sync::oneshot::Receiver<u64>>,
    pub count_door: Option<&'static str>,
}

impl CallSignal {
    pub fn new(operation: &'static str, started: std::time::Instant) -> Self {
        Self {
            operation,
            started,
            http_status: None,
            failure_kind: None,
            refusal: None,
            tool_fault: None,
            stream_fault: None,
            usage: None,
            went_away: None,
            late_frames: None,
            count_door: None,
        }
    }

    pub async fn finish(
        self,
        call: &ai_domain::Call,
        settlement: &ai_domain::Settlement,
        outcome: &ai_domain::SettlementOutcome,
        environment: crate::pass::Environment,
    ) {
        use ai_domain::{Charge, Stop};
        let (seconds, turns) = match settlement.charge {
            Charge::Audio { seconds, turns, .. } => (Some(seconds), Some(turns)),
            _ => (None, None),
        };
        let legs = outcome.legs;
        let duration_ms = self.started.elapsed().as_millis() as u64;
        let late_frames = match self.late_frames {
            Some(count) => count.await.ok(),
            None => None,
        };
        tracing::info!(
            operation = self.operation,
            product = "ai",
            door = "public",
            outcome = outcome.state.as_str(),
            id = call.id,
            label = call.label,
            client = call.client.as_str(),
            environment = environment.label(),
            tier = call.tier.as_str(),
            provider = call.route.provider.as_str(),
            requested = call.requested.as_str(),
            served = call.route.served.as_str(),
            code = settlement.code.map(StaticCode::as_str),
            went_away = self.went_away.map(WentAway::as_str),
            late_frames,
            stop = settlement.stop.map(Stop::as_str),
            state = outcome.state.as_str(),
            duration_ms,
            reservation = call.reservation.nanos(),
            charged = outcome.charged.nanos(),
            http_status = self.http_status,
            failure_kind = ?self.failure_kind,
            refusal = self.refusal.map(ai_providers::RefusalReason::as_str),
            tool_fault = self.tool_fault.map(ai_providers::ToolFault::as_str),
            stream_fault = self.stream_fault.map(ai_providers::StreamFault::as_str),
            provider_request_id = settlement.provider_request_id.as_deref(),
            count_door = self.count_door,
            input = self.usage.map(|usage| usage.input),
            output = self.usage.map(|usage| usage.output),
            cache_write = self.usage.map(|usage| usage.cache_write),
            cache_write_1h = self.usage.map(|usage| usage.cache_write_1h),
            cache_read = self.usage.map(|usage| usage.cache_read),
            seconds,
            turns,
            legs,
            "call ended"
        );
    }
}

#[derive(Default)]
struct Outcomes {
    calls: std::collections::VecDeque<(i64, bool)>,
    failed: usize,
    reported: Option<i64>,
}

#[derive(Default)]
pub struct ProviderHealth {
    outcomes: Mutex<[Outcomes; 2]>,
}

impl ProviderHealth {
    pub fn observe(
        &self,
        provider: ai_domain::Provider,
        code: Option<ai_domain::StaticCode>,
        now: i64,
    ) -> bool {
        use crate::config::{
            PROVIDER_TROUBLE_CALLS, PROVIDER_TROUBLE_PERCENT, PROVIDER_TROUBLE_WINDOW,
        };
        use ai_domain::Provider;
        let failed = matches!(
            code,
            Some(StaticCode::ProviderUnavailable | StaticCode::ProviderFailed)
        );
        let mut outcomes = self
            .outcomes
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let window = &mut outcomes[match provider {
            Provider::Anthropic => 0,
            Provider::OpenAi => 1,
        }];
        let now = window.calls.back().map_or(now, |(at, _)| now.max(*at));
        while window
            .calls
            .front()
            .is_some_and(|(at, _)| now - at >= PROVIDER_TROUBLE_WINDOW)
        {
            if let Some((_, failed)) = window.calls.pop_front() {
                window.failed -= usize::from(failed);
            }
        }
        window.calls.push_back((now, failed));
        window.failed += usize::from(failed);
        let calls = window.calls.len();
        let failed = window.failed;
        if calls < PROVIDER_TROUBLE_CALLS
            || failed * 100 < calls * PROVIDER_TROUBLE_PERCENT
            || window
                .reported
                .is_some_and(|at| now - at < PROVIDER_TROUBLE_WINDOW)
        {
            return false;
        }
        window.reported = Some(now);
        drop(outcomes);
        let operation = Warning::ProviderFailing.as_str();
        sentry::with_scope(
            |scope| {
                scope.set_tag("provider", provider.as_str());
                scope.set_fingerprint(Some(&[operation, provider.as_str()]));
            },
            || sentry::capture_message(operation, sentry::Level::Warning),
        );
        tracing::warn!(
            operation,
            provider = provider.as_str(),
            failed,
            calls,
            "the provider failed at least half its calls in the window"
        );
        true
    }
}

pub fn report_events(events: Vec<LedgerEvent>, duration: Duration) {
    let duration_ms = duration.as_millis() as u64;
    for event in events {
        match event {
            LedgerEvent::Threshold {
                budget_id,
                kind,
                limit,
                percent,
            } => {
                let operation = Warning::BudgetThreshold.as_str();
                tracing::warn!(
                    operation,
                    budget_id,
                    kind = kind.as_str(),
                    limit_nanos = limit.nanos(),
                    percent,
                    "threshold"
                );
                sentry::with_scope(
                    |scope| {
                        scope.set_tag("budget_id", budget_id.to_string());
                        scope.set_tag("kind", kind.as_str());
                        scope.set_tag("limit_nanos", limit.nanos().to_string());
                        scope.set_tag("percent", percent.to_string());
                        scope.set_fingerprint(Some(&[operation, kind.as_str()]));
                    },
                    || sentry::capture_message(operation, sentry::Level::Warning),
                );
            }
            LedgerEvent::OwnerGrant { outcome } => {
                let operation = Failure::GrantOwner;
                tracing::info!(
                    operation = operation.as_str(),
                    product = "ai",
                    door = "public",
                    outcome,
                    duration_ms,
                    "write"
                );
                if outcome == StaticCode::OwnerGrantCap.as_str() {
                    report_failure(operation, outcome, None);
                }
            }
            LedgerEvent::InstallationBind { outcome } => {
                let operation = Failure::InstallationBind;
                tracing::info!(
                    operation = operation.as_str(),
                    product = "ai",
                    door = "public",
                    outcome,
                    duration_ms,
                    "write"
                );
                if outcome == StaticCode::BindingContradiction.as_str() {
                    report_failure(operation, outcome, None);
                }
            }
            LedgerEvent::SweepEnd { call_id, state } => {
                tracing::info!(
                    operation = Failure::SweepEnd.as_str(),
                    product = "ai",
                    door = "background",
                    duration_ms,
                    id = call_id,
                    outcome = state.as_str(),
                    "write"
                );
                if state == CallState::Assumed {
                    report_failure(Failure::SweepEnd, "assumed", None);
                }
            }
            LedgerEvent::SweepFailed {
                call_id,
                code,
                cause,
            } => {
                tracing::error!(
                    operation = Failure::SweepEnd.as_str(),
                    product = "ai",
                    door = "background",
                    duration_ms,
                    id = call_id,
                    outcome = code.as_str(),
                    cause = cause.as_deref(),
                    "write"
                );
                report_failure(Failure::SweepEnd, code.as_str(), cause.as_deref());
            }
            LedgerEvent::ThresholdUnreadable => {
                report_failure(LedgerOperation::DrainEvents, "threshold_unreadable", None);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accounting_outages_keep_reports_bounded_per_operation_and_cause() {
        let reports = BoundedReports::new(crate::config::DATABASE_REPORT_INTERVAL);
        let now = Instant::now();
        assert!(reports.admit((LedgerOperation::Lock, "connection"), now));
        for elapsed in 1..60 {
            assert!(!reports.admit(
                (LedgerOperation::Lock, "connection"),
                now + Duration::from_secs(elapsed)
            ));
        }
        assert!(reports.admit(
            (LedgerOperation::Lock, "42P01"),
            now + Duration::from_secs(10)
        ));
        assert!(reports.admit(
            (LedgerOperation::Calls, "connection"),
            now + Duration::from_secs(10)
        ));
        assert!(reports.admit(
            (LedgerOperation::Lock, "connection"),
            now + crate::config::DATABASE_REPORT_INTERVAL
        ));
    }
}

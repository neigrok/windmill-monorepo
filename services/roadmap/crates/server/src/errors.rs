use std::error::Error;
use std::fmt;
use std::io;
use std::net::SocketAddr;

use actions::errors::{CallFailure, ForkFailure, GalleryFailure, ReadFailure};
use axum::http::StatusCode;
use axum::http::header::CONTENT_TYPE;
use axum::response::{IntoResponse, Response};
use binding::errors::{BindError, CallRefusal, StoredAccountError};
use domain::errors::{AskError, ForkError, IdError as DomainIdError, TextError};
use domain::ids::TreeId;
use domain::records::Parent;
use sync_core::errors::{AccountNameError, IdError, StampError};
use sync_postgres::errors::{MigrateError, ServeError};
use sync_server::errors::{
    AdapterReport, BindingError, CallError, CredentialsFault, EngineRefusal, PutAccountError,
    StoreFault,
};
use url::Url;

use crate::credentials::admission::AppInadmissible;
use crate::credentials::credential::McpKind;
use crate::credentials::platform::PlatformCredentials;
use crate::service::Listener;

// A variable the service cannot start by, named with what it must hold. No value is repeated: some are secrets.
#[derive(Debug)]
pub enum ConfigError {
    Missing(&'static str),
    NotUnicode(&'static str),
    NotASocketAddress(&'static str),
    NotADatabaseUrl(&'static str),
    NotACount(&'static str),
    NotAnOrigin(&'static str),
    NotAPlatformUrl(&'static str),
    NotADsn(&'static str),
}

impl fmt::Display for ConfigError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing(variable) => write!(formatter, "{variable} is not set"),
            Self::NotUnicode(variable) => {
                write!(formatter, "{variable} holds bytes that are not UTF-8")
            }
            Self::NotASocketAddress(variable) => {
                write!(
                    formatter,
                    "{variable} is not an address and a port, such as 0.0.0.0:8086"
                )
            }
            Self::NotADatabaseUrl(variable) => write!(
                formatter,
                "{variable} is not a PostgreSQL URL, such as postgresql://user:password@host:5432/database"
            ),
            Self::NotACount(variable) => {
                write!(formatter, "{variable} is not a whole number above 0")
            }
            Self::NotAnOrigin(variable) => write!(
                formatter,
                "{variable} names something other than an origin as a browser sends it: a scheme, a lowercase \
                 host and a port at most, such as https://windmill.works"
            ),
            Self::NotAPlatformUrl(variable) => write!(
                formatter,
                "{variable} is not the C++ backend's internal listener as http or https, a host and a port \
                 at most, such as http://server:8081"
            ),
            Self::NotADsn(variable) => write!(formatter, "{variable} is not a Sentry DSN"),
        }
    }
}

impl Error for ConfigError {}

// Why the service never served: each step of its start that failed, with what failed it.
#[derive(Debug)]
pub enum StartError {
    Binding(BindError),
    EngineThreads(io::Error),
    EngineRefused(EngineRefusal),
    Engine(BindingError),
    Doors(BindingError),
    Migrate(MigrateError),
    MigrateRoadmap(MigrateError),
    Create(StoreFault),
    ReadOpen(StoreFault),
    ReadEpoch(StoreFault),
    ReadClockFloor(StoreFault),
    ClockFloor(StampError),
    Claim(ServeError),
    Platform(reqwest::Error),
    PlatformUrl(Url),
    Bind {
        listener: Listener,
        address: SocketAddr,
        error: io::Error,
    },
}

impl fmt::Display for StartError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Binding(error) => write!(formatter, "roadmap's rails did not bind: {error}"),
            Self::EngineThreads(error) => {
                write!(formatter, "the engine's threads did not start: {error}")
            }
            Self::Engine(error) => write!(formatter, "the engine was not composed: {error}"),
            Self::Doors(error) => {
                write!(formatter, "the doors' actions were not composed: {error}")
            }
            Self::ReadOpen(fault) => {
                write!(
                    formatter,
                    "the store's read for the start did not open: {fault}"
                )
            }
            Self::ReadEpoch(fault) => write!(formatter, "the store's epoch was not read: {fault}"),
            Self::ReadClockFloor(fault) => {
                write!(formatter, "the store's clock floor was not read: {fault}")
            }
            Self::ClockFloor(error) => {
                write!(
                    formatter,
                    "the engine's clock does not start above the store's: {error}"
                )
            }
            Self::EngineRefused(refusal) => {
                write!(
                    formatter,
                    "the engine's store was not opened on its threads: {refusal}"
                )
            }
            Self::Migrate(error) => write!(formatter, "the sync schema was not migrated: {error}"),
            Self::MigrateRoadmap(error) => {
                write!(formatter, "the roadmap schema was not migrated: {error}")
            }
            Self::Create(fault) => write!(formatter, "the store was not created: {fault}"),
            Self::Claim(error) => write!(formatter, "the store was not claimed: {error}"),
            Self::Platform(error) => {
                write!(
                    formatter,
                    "the client of the platform's doors was not built: {error}"
                )
            }
            Self::PlatformUrl(url) => write!(
                formatter,
                "the platform's url {url} takes no path, so its doors cannot be named under it"
            ),
            Self::Bind {
                listener,
                address,
                error,
            } => write!(
                formatter,
                "the {} listener did not bind {address}: {error}",
                listener.name()
            ),
        }
    }
}

impl Error for StartError {}

impl From<MigrateError> for StartError {
    fn from(error: MigrateError) -> Self {
        Self::Migrate(error)
    }
}

impl From<ServeError> for StartError {
    fn from(error: ServeError) -> Self {
        Self::Claim(error)
    }
}

// Why the service stopped serving before it was told to.
#[derive(Debug)]
pub enum RunError {
    ClaimLost(StoreFault),
    ListenerEnded(Listener),
    ListenerPanicked(Listener),
}

impl fmt::Display for RunError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ClaimLost(fault) => write!(
                formatter,
                "the service's claim on the store was lost: {fault}"
            ),
            Self::ListenerEnded(listener) => {
                write!(
                    formatter,
                    "the {} listener stopped by itself",
                    listener.name()
                )
            }
            Self::ListenerPanicked(listener) => {
                write!(formatter, "the {} listener panicked", listener.name())
            }
        }
    }
}

impl Error for RunError {}

// Transient while the platform restarts or is out of reach, a fault where it answered what no resolution is.
#[derive(Debug, PartialEq, Eq)]
pub enum PlatformError {
    Unreachable,
    Late,
    BrokenOff,
    Unavailable(StatusCode),
    Refused(StatusCode),
    Misshapen,
    Foreign(McpKind),
}

impl PlatformError {
    // Late wherever the deadline cut the exchange, before the answer or within its body; else as the step failed.
    pub fn late_or(error: &reqwest::Error, failed: Self) -> Self {
        if error.is_timeout() {
            return Self::Late;
        }

        failed
    }
}

impl fmt::Display for PlatformError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let door = PlatformCredentials::DOOR;
        match self {
            Self::Unreachable => write!(formatter, "{door} could not be reached"),
            Self::Late => write!(
                formatter,
                "{door} did not answer within {} ms",
                PlatformCredentials::DEADLINE.as_millis()
            ),
            Self::BrokenOff => write!(formatter, "{door} broke off its answer before its end"),
            Self::Unavailable(status) | Self::Refused(status) => {
                write!(formatter, "{door} answered {}", status.as_u16())
            }
            Self::Misshapen => write!(formatter, "{door} answered a body that is no resolution"),
            Self::Foreign(kind) => {
                let kind = match kind {
                    McpKind::Key => "an MCP key",
                    McpKind::OAuthToken => "an OAuth token",
                };
                write!(
                    formatter,
                    "{door} answered the app's audience {kind}, which only /roadmap/mcp takes"
                )
            }
        }
    }
}

impl Error for PlatformError {}

impl From<PlatformError> for CredentialsFault {
    fn from(error: PlatformError) -> Self {
        let report = AdapterReport::new(PlatformCredentials::ADAPTER, &error.to_string());
        match error {
            PlatformError::Unreachable
            | PlatformError::Late
            | PlatformError::BrokenOff
            | PlatformError::Unavailable(_) => Self::Transient(report),
            PlatformError::Refused(_) | PlatformError::Misshapen | PlatformError::Foreign(_) => {
                Self::Fault(report)
            }
        }
    }
}

// Why the service ends with a failure once its configuration is read: its signals, its start, or its serving.
#[derive(Debug)]
pub enum ServiceError {
    Signals(io::Error),
    Start(StartError),
    Run(RunError),
}

impl fmt::Display for ServiceError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Signals(error) => write!(formatter, "the stop signals are not heard: {error}"),
            Self::Start(error) => write!(formatter, "{error}"),
            Self::Run(error) => write!(formatter, "{error}"),
        }
    }
}

impl Error for ServiceError {}

impl From<StartError> for ServiceError {
    fn from(error: StartError) -> Self {
        Self::Start(error)
    }
}

impl From<RunError> for ServiceError {
    fn from(error: RunError) -> Self {
        Self::Run(error)
    }
}

// What the service answers itself, ahead of any route.
pub enum Refusal {
    RateLimited,
}

impl IntoResponse for Refusal {
    fn into_response(self) -> Response {
        match self {
            Self::RateLimited => (
                StatusCode::TOO_MANY_REQUESTS,
                [(CONTENT_TYPE, "application/json")],
                r#"{"code":"rate_limited","error":"rate limited"}"#,
            )
                .into_response(),
        }
    }
}

// Why a name was not kept: the engine's threads were full, no store keeps the name, the account is erased, or a fault.
#[derive(Debug)]
pub enum PutAccountFailure {
    Threads(EngineRefusal),
    Name(AccountNameError),
    Erased,
    Store(StoreFault),
}

impl fmt::Display for PutAccountFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Threads(refusal) => write!(formatter, "{refusal}"),
            Self::Name(error) => write!(formatter, "the account is not named: {error}"),
            Self::Erased => formatter.write_str("the account is erased: it is named no more"),
            Self::Store(fault) => write!(formatter, "{fault}"),
        }
    }
}

impl Error for PutAccountFailure {}

impl From<EngineRefusal> for PutAccountFailure {
    fn from(refusal: EngineRefusal) -> Self {
        Self::Threads(refusal)
    }
}

impl From<PutAccountError> for PutAccountFailure {
    fn from(error: PutAccountError) -> Self {
        match error {
            PutAccountError::Name(error) => Self::Name(error),
            PutAccountError::Erased => Self::Erased,
            PutAccountError::Store(fault) => Self::Store(fault),
        }
    }
}

// Why an erasure or a footprint did not answer: the engine's threads took no more work, or the store failed.
#[derive(Debug)]
pub enum EngineFailure {
    Threads(EngineRefusal),
    Store(StoreFault),
}

impl fmt::Display for EngineFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Threads(refusal) => write!(formatter, "{refusal}"),
            Self::Store(fault) => write!(formatter, "{fault}"),
        }
    }
}

impl Error for EngineFailure {}

impl From<EngineRefusal> for EngineFailure {
    fn from(refusal: EngineRefusal) -> Self {
        Self::Threads(refusal)
    }
}

impl From<StoreFault> for EngineFailure {
    fn from(fault: StoreFault) -> Self {
        Self::Store(fault)
    }
}

// What an internal door answers in place of its success, by the class roadmap-service.md §8.5 gives it.
#[derive(Debug)]
pub enum InternalError {
    Unauthorized,
    AccountId(IdError),
    Source(DomainIdError),
    Body(serde_json::Error),
    Put(PutAccountFailure),
    Engine(EngineFailure),
    NoSource(TreeId),
    Describe(ReadFailure),
    Fork(ForkFailure),
}

impl InternalError {
    pub fn code(&self) -> InternalCode {
        match self {
            Self::Unauthorized => InternalCode::Unauthorized,
            Self::AccountId(_)
            | Self::Source(_)
            | Self::Body(_)
            | Self::Put(PutAccountFailure::Name(_))
            | Self::Fork(ForkFailure::Call(CallFailure::Caller(_))) => InternalCode::Invalid,
            Self::Put(PutAccountFailure::Erased) => InternalCode::Erased,
            Self::NoSource(_)
            | Self::Describe(ReadFailure::NoSuchTree(_))
            | Self::Fork(ForkFailure::Refused(CallRefusal::Own(ForkError::NoSuchTree {
                ..
            }))) => InternalCode::NoSource,
            Self::Fork(ForkFailure::Refused(CallRefusal::Own(ForkError::NotGranted))) => {
                InternalCode::NotGranted
            }
            Self::Fork(ForkFailure::Refused(CallRefusal::Own(ForkError::NotARoot { .. }))) => {
                InternalCode::NotARoot
            }
            Self::Fork(ForkFailure::Refused(CallRefusal::Own(ForkError::TreeIdTaken {
                ..
            }))) => InternalCode::IdTaken,
            Self::Fork(ForkFailure::Refused(CallRefusal::Own(ForkError::OverCapacity {
                ..
            }))) => InternalCode::Cap,
            Self::Fork(ForkFailure::Refused(CallRefusal::Own(ForkError::SourceMoved {
                ..
            }))) => InternalCode::SourceMoved,
            Self::Fork(ForkFailure::Refused(CallRefusal::Own(ForkError::CopyGone { .. }))) => {
                InternalCode::CopyGone
            }
            Self::Fork(ForkFailure::Stored(_)) => InternalCode::ForkFailed,
            Self::Fork(ForkFailure::Refused(CallRefusal::RequestConflict)) => {
                InternalCode::RequestConflict
            }
            Self::Fork(ForkFailure::Refused(CallRefusal::TooLarge)) => InternalCode::TooLarge,
            Self::Put(
                PutAccountFailure::Threads(_) | PutAccountFailure::Store(StoreFault::Transient(_)),
            )
            | Self::Engine(
                EngineFailure::Threads(_) | EngineFailure::Store(StoreFault::Transient(_)),
            )
            | Self::Describe(
                ReadFailure::Store(StoreFault::Transient(_))
                | ReadFailure::Account(StoredAccountError::Store(StoreFault::Transient(_))),
            )
            | Self::Fork(
                ForkFailure::Refused(CallRefusal::RequestRunning)
                | ForkFailure::Call(
                    CallFailure::Unserved(_)
                    | CallFailure::Call(CallError::Transient(StoreFault::Transient(_))),
                )
                | ForkFailure::Store(StoreFault::Transient(_))
                | ForkFailure::Account(StoredAccountError::Store(StoreFault::Transient(_))),
            ) => InternalCode::Busy,
            Self::Put(PutAccountFailure::Store(StoreFault::Fault(_)))
            | Self::Engine(EngineFailure::Store(StoreFault::Fault(_)))
            | Self::Describe(
                ReadFailure::Store(StoreFault::Fault(_))
                | ReadFailure::Account(
                    StoredAccountError::Store(StoreFault::Fault(_))
                    | StoredAccountError::Codec(_)
                    | StoredAccountError::Roadmap(_)
                    | StoredAccountError::Account(_)
                    | StoredAccountError::Folders(_),
                ),
            )
            | Self::Fork(
                ForkFailure::Call(CallFailure::Call(
                    CallError::Transient(StoreFault::Fault(_)) | CallError::Unrecorded { .. },
                ))
                | ForkFailure::Store(StoreFault::Fault(_))
                | ForkFailure::Account(
                    StoredAccountError::Store(StoreFault::Fault(_))
                    | StoredAccountError::Codec(_)
                    | StoredAccountError::Roadmap(_)
                    | StoredAccountError::Account(_)
                    | StoredAccountError::Folders(_),
                ),
            ) => InternalCode::Internal,
        }
    }
}

impl fmt::Display for InternalError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unauthorized => formatter.write_str(
                "the request's bearer is not the internal secret: send ROADMAP_INTERNAL_SECRET",
            ),
            Self::AccountId(error) => write!(formatter, "the request names no account: {error}"),
            Self::Source(error) => write!(formatter, "the source is no tree id: {error}"),
            Self::Body(error) => {
                write!(
                    formatter,
                    "the body is not the JSON object the door takes: {error}"
                )
            }
            Self::Put(failure) => write!(formatter, "{failure}"),
            Self::Engine(failure) => write!(formatter, "{failure}"),
            Self::NoSource(tree) => write!(
                formatter,
                "{} is no open roadmap's root: link the root of an open roadmap",
                tree.text()
            ),
            Self::Describe(failure) => write!(formatter, "{failure}"),
            Self::Fork(failure) => write!(formatter, "{failure}"),
        }
    }
}

impl Error for InternalError {}

impl From<PutAccountFailure> for InternalError {
    fn from(failure: PutAccountFailure) -> Self {
        Self::Put(failure)
    }
}

impl From<EngineFailure> for InternalError {
    fn from(failure: EngineFailure) -> Self {
        Self::Engine(failure)
    }
}

impl From<ReadFailure> for InternalError {
    fn from(failure: ReadFailure) -> Self {
        Self::Describe(failure)
    }
}

impl From<ForkFailure> for InternalError {
    fn from(failure: ForkFailure) -> Self {
        Self::Fork(failure)
    }
}

// An internal door's failure by the code its body carries, each with its status and how it is told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InternalCode {
    Unauthorized,
    Invalid,
    NotGranted,
    NoSource,
    Erased,
    NotARoot,
    IdTaken,
    Cap,
    SourceMoved,
    CopyGone,
    ForkFailed,
    RequestConflict,
    TooLarge,
    Busy,
    Internal,
}

impl InternalCode {
    pub fn name(self) -> &'static str {
        match self {
            Self::Unauthorized => "unauthorized",
            Self::Invalid => "invalid",
            Self::NotGranted => "not-granted",
            Self::NoSource => "no-source",
            Self::Erased => "erased",
            Self::NotARoot => "not-a-root",
            Self::IdTaken => "id-taken",
            Self::Cap => "cap",
            Self::SourceMoved => "source-moved",
            Self::CopyGone => "copy-gone",
            Self::ForkFailed => "fork-failed",
            Self::RequestConflict => "request-conflict",
            Self::TooLarge => "too-large",
            Self::Busy => "busy",
            Self::Internal => "internal",
        }
    }

    pub fn status(self) -> StatusCode {
        match self {
            Self::Unauthorized => StatusCode::UNAUTHORIZED,
            Self::Invalid => StatusCode::BAD_REQUEST,
            Self::NotGranted => StatusCode::FORBIDDEN,
            Self::NoSource => StatusCode::NOT_FOUND,
            Self::Erased => StatusCode::GONE,
            Self::NotARoot
            | Self::IdTaken
            | Self::Cap
            | Self::SourceMoved
            | Self::CopyGone
            | Self::ForkFailed
            | Self::RequestConflict
            | Self::TooLarge => StatusCode::CONFLICT,
            Self::Busy => StatusCode::SERVICE_UNAVAILABLE,
            Self::Internal => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    pub fn outcome(self) -> InternalOutcome {
        match self {
            Self::Unauthorized
            | Self::Invalid
            | Self::NotGranted
            | Self::NoSource
            | Self::Erased
            | Self::NotARoot
            | Self::IdTaken
            | Self::Cap
            | Self::SourceMoved
            | Self::CopyGone
            | Self::RequestConflict
            | Self::TooLarge => InternalOutcome::Refused,
            Self::ForkFailed => InternalOutcome::Failed,
            Self::Busy => InternalOutcome::Transient,
            Self::Internal => InternalOutcome::Fault,
        }
    }
}

// How an internal door's failure is told: the platform's to mend, ours for good, a moment's to pass, or ours to report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InternalOutcome {
    Refused,
    Failed,
    Transient,
    Fault,
}

impl InternalOutcome {
    pub fn name(self) -> &'static str {
        match self {
            Self::Refused => "refused",
            Self::Failed => "failed",
            Self::Transient => "transient",
            Self::Fault => "fault",
        }
    }
}

// What a REST request sent that its route takes nothing from, worded from what was sent.
#[derive(Debug)]
pub enum SentError {
    Tree(String),
    Body(serde_json::Error),
    CopyId(DomainIdError),
    CopyTitle(TextError),
    Request(DomainIdError),
    KeyNotText,
    RequestsDiffer { body: String, header: String },
    NoRequest,
    SignedOut,
}

impl fmt::Display for SentError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Tree(sent) => write!(formatter, "no such tree: {sent} is no tree id"),
            Self::Body(error) => {
                write!(
                    formatter,
                    "the body is not the JSON object the route takes: {error}"
                )
            }
            Self::CopyId(error) => write!(formatter, "the copy's id is refused: {error}"),
            Self::CopyTitle(error) => write!(formatter, "the copy's title is refused: {error}"),
            Self::Request(error) => write!(formatter, "{error}"),
            Self::KeyNotText => write!(
                formatter,
                "the Idempotency-Key must be visible ASCII text: send the id as requestId in the body instead"
            ),
            Self::RequestsDiffer { body, header } => write!(
                formatter,
                "the body's requestId {body} and the Idempotency-Key {header} name two requests: send one, or the same id in both"
            ),
            Self::NoRequest => write!(
                formatter,
                "send a requestId in the body or an Idempotency-Key header: a fork is made once for each request id"
            ),
            Self::SignedOut => write!(formatter, "sign in to fork"),
        }
    }
}

impl Error for SentError {}

// A REST route's refusal or failure as the apps parse it; a failure's sentence never says what failed.
#[derive(Debug)]
pub enum ApiError {
    Refused {
        status: StatusCode,
        code: &'static str,
        sentence: String,
    },
    NotARoot {
        place: Parent,
        root: TreeId,
        sentence: String,
    },
    Busy {
        cause: String,
    },
    Fault {
        cause: String,
    },
}

impl ApiError {
    pub const BUSY: &str = "the roadmap service is busy for now: send the request again shortly";
    pub const FAULT: &str = "the roadmap service failed, and the failure is reported";

    pub fn refused(status: StatusCode, code: &'static str, refusal: &dyn fmt::Display) -> Self {
        Self::Refused {
            status,
            code,
            sentence: refusal.to_string(),
        }
    }

    pub fn busy(cause: &dyn fmt::Display) -> Self {
        Self::Busy {
            cause: cause.to_string(),
        }
    }

    pub fn fault(cause: &dyn fmt::Display) -> Self {
        Self::Fault {
            cause: cause.to_string(),
        }
    }

    pub fn status(&self) -> StatusCode {
        match self {
            Self::Refused { status, .. } => *status,
            Self::NotARoot { .. } => StatusCode::CONFLICT,
            Self::Busy { .. } => StatusCode::SERVICE_UNAVAILABLE,
            Self::Fault { .. } => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    pub fn code(&self) -> &'static str {
        match self {
            Self::Refused { code, .. } => code,
            Self::NotARoot { .. } => "not-a-root",
            Self::Busy { .. } => "busy",
            Self::Fault { .. } => "internal",
        }
    }

    pub fn sentence(&self) -> &str {
        match self {
            Self::Refused { sentence, .. } | Self::NotARoot { sentence, .. } => sentence,
            Self::Busy { .. } => Self::BUSY,
            Self::Fault { .. } => Self::FAULT,
        }
    }
}

impl fmt::Display for ApiError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused { sentence, .. } | Self::NotARoot { sentence, .. } => {
                formatter.write_str(sentence)
            }
            Self::Busy { cause } | Self::Fault { cause } => formatter.write_str(cause),
        }
    }
}

impl Error for ApiError {}

impl From<SentError> for ApiError {
    fn from(error: SentError) -> Self {
        match error {
            SentError::Tree(_) => Self::refused(StatusCode::NOT_FOUND, "no-such-tree", &error),
            SentError::Body(_) => Self::refused(StatusCode::BAD_REQUEST, "bad-body", &error),
            SentError::CopyId(_) => Self::refused(StatusCode::BAD_REQUEST, "bad-id", &error),
            SentError::CopyTitle(_) => Self::refused(StatusCode::BAD_REQUEST, "bad-title", &error),
            SentError::Request(_)
            | SentError::KeyNotText
            | SentError::RequestsDiffer { .. }
            | SentError::NoRequest => {
                Self::refused(StatusCode::BAD_REQUEST, "bad-request-id", &error)
            }
            SentError::SignedOut => {
                Self::refused(StatusCode::UNAUTHORIZED, "unauthenticated", &error)
            }
        }
    }
}

impl From<AppInadmissible> for ApiError {
    fn from(inadmissible: AppInadmissible) -> Self {
        match inadmissible {
            AppInadmissible::Unnamed => {
                Self::refused(StatusCode::UNAUTHORIZED, "unauthenticated", &inadmissible)
            }
            AppInadmissible::Unresolved(_) => Self::busy(&inadmissible),
        }
    }
}

impl From<AskError> for ApiError {
    fn from(error: AskError) -> Self {
        match error {
            AskError::Limit { .. } => Self::refused(StatusCode::BAD_REQUEST, "bad-limit", &error),
            AskError::Since { .. } => Self::refused(StatusCode::BAD_REQUEST, "bad-since", &error),
            AskError::Cursor { .. } => {
                Self::refused(StatusCode::BAD_REQUEST, "unknown-cursor", &error)
            }
        }
    }
}

impl From<ReadFailure> for ApiError {
    fn from(failure: ReadFailure) -> Self {
        match failure {
            ReadFailure::NoSuchTree(_) => {
                Self::refused(StatusCode::NOT_FOUND, "no-such-tree", &failure)
            }
            ReadFailure::Store(StoreFault::Transient(_))
            | ReadFailure::Account(StoredAccountError::Store(StoreFault::Transient(_))) => {
                Self::busy(&failure)
            }
            ReadFailure::Store(StoreFault::Fault(_))
            | ReadFailure::Account(
                StoredAccountError::Store(StoreFault::Fault(_))
                | StoredAccountError::Codec(_)
                | StoredAccountError::Roadmap(_)
                | StoredAccountError::Account(_)
                | StoredAccountError::Folders(_),
            ) => Self::fault(&failure),
        }
    }
}

impl From<GalleryFailure> for ApiError {
    fn from(failure: GalleryFailure) -> Self {
        match failure {
            GalleryFailure::Asked(error) => Self::from(error),
            GalleryFailure::Store(StoreFault::Transient(_))
            | GalleryFailure::Account(StoredAccountError::Store(StoreFault::Transient(_))) => {
                Self::busy(&failure)
            }
            GalleryFailure::Store(StoreFault::Fault(_))
            | GalleryFailure::Account(
                StoredAccountError::Store(StoreFault::Fault(_))
                | StoredAccountError::Codec(_)
                | StoredAccountError::Roadmap(_)
                | StoredAccountError::Account(_)
                | StoredAccountError::Folders(_),
            ) => Self::fault(&failure),
        }
    }
}

impl From<ForkFailure> for ApiError {
    fn from(failure: ForkFailure) -> Self {
        match failure {
            ForkFailure::Refused(CallRefusal::Own(ForkError::NotARoot { tree, place, root })) => {
                let sentence = ForkError::NotARoot {
                    tree,
                    place: place.clone(),
                    root,
                }
                .to_string();
                Self::NotARoot {
                    place,
                    root,
                    sentence,
                }
            }
            ForkFailure::Refused(CallRefusal::Own(ForkError::NotGranted)) => {
                Self::refused(StatusCode::FORBIDDEN, "not-granted", &failure)
            }
            ForkFailure::Refused(CallRefusal::Own(ForkError::NoSuchTree { .. })) => {
                Self::refused(StatusCode::NOT_FOUND, "no-such-tree", &failure)
            }
            ForkFailure::Refused(CallRefusal::Own(ForkError::TreeIdTaken { .. })) => {
                Self::refused(StatusCode::CONFLICT, "id-taken", &failure)
            }
            ForkFailure::Refused(CallRefusal::Own(ForkError::OverCapacity { .. })) => {
                Self::refused(StatusCode::CONFLICT, "cap", &failure)
            }
            ForkFailure::Refused(CallRefusal::Own(ForkError::SourceMoved { .. })) => {
                Self::refused(StatusCode::CONFLICT, "source-moved", &failure)
            }
            ForkFailure::Refused(CallRefusal::Own(ForkError::CopyGone { .. })) => {
                Self::refused(StatusCode::CONFLICT, "copy-gone", &failure)
            }
            ForkFailure::Refused(CallRefusal::RequestConflict) => {
                Self::refused(StatusCode::CONFLICT, "request-conflict", &failure)
            }
            ForkFailure::Refused(CallRefusal::TooLarge) => {
                Self::refused(StatusCode::CONFLICT, "too-large", &failure)
            }
            ForkFailure::Stored(_) => Self::refused(StatusCode::CONFLICT, "fork-failed", &failure),
            ForkFailure::Refused(CallRefusal::RequestRunning)
            | ForkFailure::Call(
                CallFailure::Unserved(_)
                | CallFailure::Call(CallError::Transient(StoreFault::Transient(_))),
            )
            | ForkFailure::Store(StoreFault::Transient(_))
            | ForkFailure::Account(StoredAccountError::Store(StoreFault::Transient(_))) => {
                Self::busy(&failure)
            }
            ForkFailure::Call(
                CallFailure::Caller(_)
                | CallFailure::Call(
                    CallError::Transient(StoreFault::Fault(_)) | CallError::Unrecorded { .. },
                ),
            )
            | ForkFailure::Store(StoreFault::Fault(_))
            | ForkFailure::Account(
                StoredAccountError::Store(StoreFault::Fault(_))
                | StoredAccountError::Codec(_)
                | StoredAccountError::Roadmap(_)
                | StoredAccountError::Account(_)
                | StoredAccountError::Folders(_),
            ) => Self::fault(&failure),
        }
    }
}

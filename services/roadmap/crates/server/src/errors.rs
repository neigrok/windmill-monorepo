use std::error::Error;
use std::fmt;
use std::io;
use std::net::SocketAddr;

use axum::http::StatusCode;
use axum::http::header::CONTENT_TYPE;
use axum::response::{IntoResponse, Response};
use binding::errors::BindError;
use sync_core::errors::{AccountNameError, IdError, StampError};
use sync_postgres::errors::{MigrateError, ServeError};
use sync_server::errors::{
    AdapterReport, BindingError, CredentialsFault, EngineRefusal, PutAccountError, StoreFault,
};
use url::Url;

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
    AccountId(IdError),
    Body(serde_json::Error),
    Put(PutAccountFailure),
    Engine(EngineFailure),
}

impl InternalError {
    pub fn status(&self) -> StatusCode {
        match self {
            Self::AccountId(_) | Self::Body(_) | Self::Put(PutAccountFailure::Name(_)) => {
                StatusCode::BAD_REQUEST
            }
            Self::Put(PutAccountFailure::Erased) => StatusCode::GONE,
            Self::Put(
                PutAccountFailure::Threads(_) | PutAccountFailure::Store(StoreFault::Transient(_)),
            )
            | Self::Engine(
                EngineFailure::Threads(_) | EngineFailure::Store(StoreFault::Transient(_)),
            ) => StatusCode::SERVICE_UNAVAILABLE,
            Self::Put(PutAccountFailure::Store(StoreFault::Fault(_)))
            | Self::Engine(EngineFailure::Store(StoreFault::Fault(_))) => {
                StatusCode::INTERNAL_SERVER_ERROR
            }
        }
    }

    pub fn outcome(&self) -> InternalOutcome {
        match self {
            Self::AccountId(_)
            | Self::Body(_)
            | Self::Put(PutAccountFailure::Name(_) | PutAccountFailure::Erased) => {
                InternalOutcome::Refused
            }
            Self::Put(
                PutAccountFailure::Threads(_) | PutAccountFailure::Store(StoreFault::Transient(_)),
            )
            | Self::Engine(
                EngineFailure::Threads(_) | EngineFailure::Store(StoreFault::Transient(_)),
            ) => InternalOutcome::Transient,
            Self::Put(PutAccountFailure::Store(StoreFault::Fault(_)))
            | Self::Engine(EngineFailure::Store(StoreFault::Fault(_))) => InternalOutcome::Fault,
        }
    }
}

impl fmt::Display for InternalError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AccountId(error) => write!(formatter, "the path names no account: {error}"),
            Self::Body(error) => {
                write!(formatter, "the body is not {{\"name\": text}}: {error}")
            }
            Self::Put(failure) => write!(formatter, "{failure}"),
            Self::Engine(failure) => write!(formatter, "{failure}"),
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

// How an internal door's failure is told: the platform's to mend, a moment's to pass, or ours to report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InternalOutcome {
    Refused,
    Transient,
    Fault,
}

impl InternalOutcome {
    pub fn name(self) -> &'static str {
        match self {
            Self::Refused => "refused",
            Self::Transient => "transient",
            Self::Fault => "fault",
        }
    }
}

use std::error::Error;
use std::fmt;
use std::io;

use axum::extract::rejection::BytesRejection;
use axum::http::StatusCode;
use service_mcp::tools::CatalogueError;
use sync_core::errors::{AccountNameError, IdError, StampError};
use sync_core::limits::ByteCount;
use sync_core::seq::FenceOrder;
use sync_http::errors::ShareRefusal;
use sync_postgres::errors::{MigrateError, ServeError};
use sync_server::errors::{
    AdapterReport, BindingError, CredentialsFault, EngineRefusal, FenceError, PutAccountError,
    StoreFault, TransientCause,
};
use tokio::task::JoinError;

use crate::credentials::credential::McpKind;
use crate::credentials::platform::PlatformCredentials;
use crate::credentials::platform_client::PlatformClient;
use crate::failure::{BodyFault, Failure};
use crate::internal::doors::InternalDoor;
use crate::line::NoPlace;
use crate::product::Product;
use crate::running::Listener;
use crate::settings::ListenAddress;

// A variable the service cannot start by, named with what it must hold. No value is repeated: some are secrets.
#[derive(Debug)]
pub enum ConfigError {
    Missing(String),
    NotUnicode(String),
    NotAListenAddress {
        variable: String,
        such_as: String,
    },
    NotADatabaseUrl(String),
    NotACount(String),
    HoldsNoWholeAnswer {
        variable: String,
        least: ByteCount,
        longest: ByteCount,
    },
    NotAnOrigin(String),
    NotAServiceUrl(String),
    NotADsn(String),
}

impl fmt::Display for ConfigError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing(variable) => write!(formatter, "{variable} is not set"),
            Self::NotUnicode(variable) => {
                write!(formatter, "{variable} holds bytes that are not UTF-8")
            }
            Self::NotAListenAddress { variable, such_as } => {
                write!(
                    formatter,
                    "{variable} is not a host and a port, such as {such_as}"
                )
            }
            Self::NotADatabaseUrl(variable) => write!(
                formatter,
                "{variable} is not a PostgreSQL URL, such as postgresql://user:password@host:5432/database"
            ),
            Self::NotACount(variable) => {
                write!(formatter, "{variable} is not a whole number above 0")
            }
            Self::HoldsNoWholeAnswer {
                variable,
                least,
                longest,
            } => write!(
                formatter,
                "{variable} is below {}, the MiB whose part for the sync doors holds the {} their longest answer takes",
                least.get().div_ceil(1_048_576),
                longest.get().div_ceil(1_048_576)
            ),
            Self::NotAnOrigin(variable) => write!(
                formatter,
                "{variable} names something other than an origin as a browser sends it: a scheme, a lowercase \
                 host and a port at most, such as https://windmill.works"
            ),
            Self::NotAServiceUrl(variable) => write!(
                formatter,
                "{variable} is not a service beside this one as http or https, a host and a port at most, such \
                 as http://server:8081"
            ),
            Self::NotADsn(variable) => write!(formatter, "{variable} is not a Sentry DSN"),
        }
    }
}

impl Error for ConfigError {}

// Why a service never served: each step of its start that failed, with what failed it.
#[derive(Debug)]
pub enum StartError {
    EngineThreads(io::Error),
    EngineRefused(EngineRefusal),
    Engine(BindingError),
    Doors(BindingError),
    Migrate(MigrateError),
    MigrateProduct {
        product: Product,
        error: MigrateError,
    },
    Create(StoreFault),
    ReadOpen(StoreFault),
    ReadEpoch(StoreFault),
    ReadClockFloor(StoreFault),
    ClockFloor(StampError),
    Claim(ServeError),
    Platform(reqwest::Error),
    NoAgents(Product),
    Catalogue(CatalogueError),
    Bind {
        listener: Listener,
        address: ListenAddress,
        error: io::Error,
    },
}

impl fmt::Display for StartError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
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
            // The migration is the first to ask for a connection, so none came to it is no fault of the schema's.
            Self::Migrate(MigrateError::Store(StoreFault::Transient(TransientCause::Pool(
                report,
            )))) => {
                write!(
                    formatter,
                    "the database gave no connection to start with: {report}"
                )
            }
            Self::Migrate(error) => write!(formatter, "the sync schema was not migrated: {error}"),
            Self::MigrateProduct { product, error } => {
                let name = product.name();
                write!(formatter, "the {name} schema was not migrated: {error}")
            }
            Self::Create(fault) => write!(formatter, "the store was not created: {fault}"),
            Self::Claim(error) => write!(formatter, "the store was not claimed: {error}"),
            Self::Platform(error) => {
                write!(
                    formatter,
                    "the client of the platform's doors was not built: {error}"
                )
            }
            Self::NoAgents(product) => write!(
                formatter,
                "the {} service keeps no room for agents: a product that serves them says so by `with_agents`",
                product.name()
            ),
            Self::Catalogue(error) => write!(formatter, "the tools are not served: {error}"),
            Self::Bind {
                listener,
                address,
                error,
            } => write!(
                formatter,
                "the {} listener did not bind {}: {error}",
                listener.name(),
                address.as_str()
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

impl From<CatalogueError> for StartError {
    fn from(error: CatalogueError) -> Self {
        Self::Catalogue(error)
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
    Foreign { kind: McpKind, product: Product },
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
                PlatformClient::DEADLINE.as_millis()
            ),
            Self::BrokenOff => write!(formatter, "{door} broke off its answer before its end"),
            Self::Unavailable(status) | Self::Refused(status) => {
                write!(formatter, "{door} answered {}", status.as_u16())
            }
            Self::Misshapen => write!(formatter, "{door} answered a body that is no resolution"),
            Self::Foreign { kind, product } => {
                let kind = match kind {
                    McpKind::Key => "an MCP key",
                    McpKind::OAuthToken => "an OAuth token",
                };
                write!(
                    formatter,
                    "{door} answered the app's audience {kind}, which only {} takes",
                    product.mcp_path()
                )
            }
        }
    }
}

impl Error for PlatformError {}

impl From<PlatformError> for CredentialsFault {
    fn from(error: PlatformError) -> Self {
        let report = AdapterReport::new(PlatformClient::ADAPTER, &error.to_string());
        match error {
            PlatformError::Unreachable
            | PlatformError::Late
            | PlatformError::BrokenOff
            | PlatformError::Unavailable(_) => Self::Transient(report),
            PlatformError::Refused(_)
            | PlatformError::Misshapen
            | PlatformError::Foreign { .. } => Self::Fault(report),
        }
    }
}

// Why the service ends with a failure once its configuration is read: its signals, its own start (`S`), or its serving.
#[derive(Debug)]
pub enum ServiceError<S> {
    Signals(io::Error),
    Start(S),
    Run(RunError),
}

impl<S: fmt::Display> fmt::Display for ServiceError<S> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Signals(error) => write!(formatter, "the stop signals are not heard: {error}"),
            Self::Start(error) => write!(formatter, "{error}"),
            Self::Run(error) => write!(formatter, "{error}"),
        }
    }
}

impl<S: Error> Error for ServiceError<S> {}

impl<S> From<RunError> for ServiceError<S> {
    fn from(error: RunError) -> Self {
        Self::Run(error)
    }
}

// Why a request's body was not read whole: past its route's bound, broken off, without room to hold it, or at the stop.
#[derive(Debug)]
pub enum UnreadBody {
    TooLong { most: ByteCount },
    BrokenOff(axum::Error),
    NoRoom(ShareRefusal),
    Stopping,
}

impl UnreadBody {
    pub fn outcome(&self) -> &'static str {
        match self {
            Self::TooLong { .. } => "too-long",
            Self::BrokenOff(_) => "broken-body",
            Self::NoRoom(refusal) => refusal.name(),
            Self::Stopping => "stopping",
        }
    }
}

impl fmt::Display for UnreadBody {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLong { most } => {
                write!(formatter, "the body is longer than {} bytes", most.get())
            }
            Self::BrokenOff(error) => write!(formatter, "the body broke off: {error}"),
            Self::NoRoom(refusal) => write!(formatter, "{refusal}"),
            Self::Stopping => write!(formatter, "the service stops"),
        }
    }
}

impl Error for UnreadBody {}

impl From<axum::Error> for UnreadBody {
    fn from(error: axum::Error) -> Self {
        Self::BrokenOff(error)
    }
}

// An internal door's body, which axum reads for it up to the doors' bound.
impl From<BytesRejection> for UnreadBody {
    fn from(unread: BytesRejection) -> Self {
        match unread.status() == StatusCode::PAYLOAD_TOO_LARGE {
            true => Self::TooLong {
                most: InternalDoor::BODY_BYTES,
            },
            false => Self::BrokenOff(axum::Error::new(unread)),
        }
    }
}

impl From<ShareRefusal> for UnreadBody {
    fn from(refusal: ShareRefusal) -> Self {
        Self::NoRoom(refusal)
    }
}

// No room to hold it, or a service that stops, passes in a moment; a body too long or broken off is its sender's to mend.
impl From<&UnreadBody> for Failure {
    fn from(unread: &UnreadBody) -> Self {
        match unread {
            UnreadBody::TooLong { .. } => {
                Self::refused(StatusCode::PAYLOAD_TOO_LARGE, "bad-body", unread)
            }
            UnreadBody::BrokenOff(_) => Self::refused(StatusCode::BAD_REQUEST, "bad-body", unread),
            UnreadBody::NoRoom(_) | UnreadBody::Stopping => Self::busy(unread),
        }
    }
}

// Why an account's work was not run: the account has as many exchanges under way as it may, or the threads took no more.
#[derive(Debug)]
pub enum Unturned {
    Exchanges { most: usize },
    Threads(EngineRefusal),
}

impl fmt::Display for Unturned {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Exchanges { most } => write!(
                formatter,
                "the account has {most} exchanges under way already, as many as one account may: retry once one ends"
            ),
            Self::Threads(refusal) => write!(formatter, "{refusal}"),
        }
    }
}

impl Error for Unturned {}

// Why what `HeavyReads` serves has no answer: no share of its room, no place in its line, or a read that ended short.
#[derive(Debug)]
pub enum UnservedRead {
    NoRoom(ShareRefusal),
    NoPlace(NoPlace),
    Ended,
}

impl fmt::Display for UnservedRead {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoRoom(refusal) => write!(formatter, "{refusal}"),
            Self::NoPlace(no_place) => write!(formatter, "{no_place}"),
            Self::Ended => formatter.write_str("the read ended before its answer"),
        }
    }
}

impl Error for UnservedRead {}

impl From<ShareRefusal> for UnservedRead {
    fn from(refusal: ShareRefusal) -> Self {
        Self::NoRoom(refusal)
    }
}

impl From<NoPlace> for UnservedRead {
    fn from(no_place: NoPlace) -> Self {
        Self::NoPlace(no_place)
    }
}

// A task ends short only by a panic, or with the service. What panicked may quote what was read.
impl From<JoinError> for UnservedRead {
    fn from(_: JoinError) -> Self {
        Self::Ended
    }
}

// A panic has its ERROR line already.
impl From<UnservedRead> for Failure {
    fn from(unserved: UnservedRead) -> Self {
        match unserved {
            UnservedRead::NoRoom(_) | UnservedRead::NoPlace(_) => Self::busy(&unserved),
            UnservedRead::Ended => Self::reported(&unserved),
        }
    }
}

// Why a name was not kept: the threads were full, no store keeps the name, the account is fenced or erased, or a fault.
#[derive(Debug)]
pub enum PutAccountFailure {
    Threads(EngineRefusal),
    Name(AccountNameError),
    Fenced,
    Erased,
    Store(StoreFault),
}

impl fmt::Display for PutAccountFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Threads(refusal) => write!(formatter, "{refusal}"),
            Self::Name(error) => write!(formatter, "the account is not named: {error}"),
            Self::Fenced => formatter.write_str(
                "the account is fenced: it is named no more until its fence is released",
            ),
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
            PutAccountError::Fenced => Self::Fenced,
            PutAccountError::Erased => Self::Erased,
            PutAccountError::Store(fault) => Self::Store(fault),
        }
    }
}

// Why a fence was not asked: the threads took no more, a link drew a later order first, or the store failed.
#[derive(Debug)]
pub enum FenceFailure {
    Threads(EngineRefusal),
    Superseded { sent: FenceOrder, kept: FenceOrder },
    Store(StoreFault),
}

impl fmt::Display for FenceFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Threads(refusal) => write!(formatter, "{refusal}"),
            Self::Superseded { sent, kept } => write!(
                formatter,
                "the fence of order {} is not raised: the account's fence was raised or released at order {} already",
                sent.get(),
                kept.get()
            ),
            Self::Store(fault) => write!(formatter, "{fault}"),
        }
    }
}

impl Error for FenceFailure {}

impl From<EngineRefusal> for FenceFailure {
    fn from(refusal: EngineRefusal) -> Self {
        Self::Threads(refusal)
    }
}

impl From<FenceError> for FenceFailure {
    fn from(error: FenceError) -> Self {
        match error {
            FenceError::Superseded { sent, kept } => Self::Superseded { sent, kept },
            FenceError::Store(fault) => Self::Store(fault),
        }
    }
}

// Why an erasure, a footprint or a release did not answer: too many erasures, full threads, or the store failed.
#[derive(Debug)]
pub enum EngineFailure {
    Crowded { most: usize },
    Threads(EngineRefusal),
    Store(StoreFault),
}

impl fmt::Display for EngineFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Crowded { most } => write!(
                formatter,
                "{most} erasures are running already, as many as the engine runs at once: retry shortly"
            ),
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

// What an internal door answers in place of its success, each failure classed by its `code`.
#[derive(Debug)]
pub enum InternalError {
    Unauthorized { product: Product },
    AccountId(IdError),
    Unread(UnreadBody),
    Body(serde_json::Error),
    NameOrder(u64),
    FenceOrder(u64),
    Put(PutAccountFailure),
    Fence(FenceFailure),
    Engine(EngineFailure),
}

impl fmt::Display for InternalError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unauthorized { product } => write!(
                formatter,
                "the request's bearer is not the internal secret: send {}",
                product.variable("INTERNAL_SECRET")
            ),
            Self::AccountId(error) => write!(formatter, "the request names no account: {error}"),
            Self::Unread(unread) => write!(formatter, "{unread}"),
            Self::Body(error) => write!(formatter, "{}", BodyFault::new(error)),
            Self::NameOrder(order) => write!(
                formatter,
                "the name's order {order} is outside 1 to 2^53 - 1, the orders a name is sent with"
            ),
            Self::FenceOrder(order) => write!(
                formatter,
                "the fence's order {order} is outside 1 to 2^53 - 1, the orders a link draws"
            ),
            Self::Put(failure) => write!(formatter, "{failure}"),
            Self::Fence(failure) => write!(formatter, "{failure}"),
            Self::Engine(failure) => write!(formatter, "{failure}"),
        }
    }
}

impl Error for InternalError {}

impl From<BytesRejection> for InternalError {
    fn from(unread: BytesRejection) -> Self {
        Self::Unread(UnreadBody::from(unread))
    }
}

impl From<PutAccountFailure> for InternalError {
    fn from(failure: PutAccountFailure) -> Self {
        Self::Put(failure)
    }
}

impl From<FenceFailure> for InternalError {
    fn from(failure: FenceFailure) -> Self {
        Self::Fence(failure)
    }
}

impl From<EngineFailure> for InternalError {
    fn from(failure: EngineFailure) -> Self {
        Self::Engine(failure)
    }
}

// Told by its class, and logged without anything a body said, which may be a person's words in the wrong place.
impl From<InternalError> for Failure {
    fn from(error: InternalError) -> Self {
        match &error {
            InternalError::Unread(unread) => Self::from(unread),
            InternalError::Unauthorized { .. } => {
                Self::refused(StatusCode::UNAUTHORIZED, "unauthorized", &error)
            }
            InternalError::AccountId(_) => Self::refused_quoting(
                StatusCode::BAD_REQUEST,
                "invalid",
                &error,
                "the request names no account".to_owned(),
            ),
            InternalError::Body(_)
            | InternalError::NameOrder(_)
            | InternalError::FenceOrder(_)
            | InternalError::Put(PutAccountFailure::Name(_)) => {
                Self::refused(StatusCode::BAD_REQUEST, "invalid", &error)
            }
            InternalError::Fence(FenceFailure::Superseded { .. }) => {
                Self::refused(StatusCode::CONFLICT, "fence-superseded", &error)
            }
            InternalError::Put(PutAccountFailure::Erased) => {
                Self::refused(StatusCode::GONE, "erased", &error)
            }
            InternalError::Put(
                PutAccountFailure::Threads(_)
                | PutAccountFailure::Fenced
                | PutAccountFailure::Store(StoreFault::Transient(_)),
            )
            | InternalError::Fence(
                FenceFailure::Threads(_) | FenceFailure::Store(StoreFault::Transient(_)),
            )
            | InternalError::Engine(
                EngineFailure::Crowded { .. }
                | EngineFailure::Threads(_)
                | EngineFailure::Store(StoreFault::Transient(_)),
            ) => Self::busy(&error),
            InternalError::Put(PutAccountFailure::Store(StoreFault::Fault(_)))
            | InternalError::Fence(FenceFailure::Store(StoreFault::Fault(_)))
            | InternalError::Engine(EngineFailure::Store(StoreFault::Fault(_))) => {
                Self::fault(&error)
            }
        }
    }
}

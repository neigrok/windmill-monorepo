use std::error::Error;
use std::fmt;
use std::io;
use std::path::PathBuf;

use actions::errors::{CallFailure, ForkFailure, GalleryFailure, ReadFailure};
use axum::http::StatusCode;
use axum::http::header::CONTENT_TYPE;
use axum::response::{IntoResponse, Response};
use binding::errors::{BindError, CallRefusal, StoredAccountError};
use domain::errors::{AskError, ForkError, IdError as DomainIdError, TextError};
use domain::ids::TreeId;
use domain::records::Parent;
use serde_json::error::Category;
use sync_core::errors::{AccountNameError, IdError, StampError};
use sync_core::limits::ByteCount;
use sync_core::seq::FenceOrder;
use sync_http::errors::ShareRefusal;
use sync_postgres::errors::{MigrateError, ServeError};
use sync_server::errors::{
    AdapterReport, BindingError, CallError, CredentialsFault, EngineRefusal, FenceError,
    PutAccountError, StoreFault,
};
use url::Url;

use crate::config::ListenAddress;
use crate::credentials::admission::AppInadmissible;
use crate::credentials::credential::McpKind;
use crate::credentials::platform::PlatformCredentials;
use crate::public::pages::shell::ShellFile;
use crate::service::Listener;

// A variable the service cannot start by, named with what it must hold. No value is repeated: some are secrets.
#[derive(Debug)]
pub enum ConfigError {
    Missing(&'static str),
    NotUnicode(&'static str),
    NotAListenAddress(&'static str),
    NotADatabaseUrl(&'static str),
    NotACount(&'static str),
    HoldsNoWholeAnswer {
        variable: &'static str,
        least: ByteCount,
        longest: ByteCount,
    },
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
            Self::NotAListenAddress(variable) => {
                write!(
                    formatter,
                    "{variable} is not a host and a port, such as 0.0.0.0:8086"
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
    WebRootUnread(UnreadShell),
    WebRootUnmarked(UnmarkedShell),
    Bind {
        listener: Listener,
        address: ListenAddress,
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
            Self::WebRootUnread(unread) => write!(
                formatter,
                "WINDMILL_WEB_ROOT holds no web the pages can be served from: {unread}"
            ),
            Self::WebRootUnmarked(unmarked) => write!(
                formatter,
                "WINDMILL_WEB_ROOT holds no web the pages can be served from: {unmarked}"
            ),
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

impl From<ServeError> for StartError {
    fn from(error: ServeError) -> Self {
        Self::Claim(error)
    }
}

impl From<UnreadShell> for StartError {
    fn from(unread: UnreadShell) -> Self {
        Self::WebRootUnread(unread)
    }
}

impl From<UnmarkedShell> for StartError {
    fn from(unmarked: UnmarkedShell) -> Self {
        Self::WebRootUnmarked(unmarked)
    }
}

// A page's shell the web root could not give: the file, where it was looked for, and why. No roadmap's text.
#[derive(Debug)]
pub struct UnreadShell {
    file: ShellFile,
    path: PathBuf,
    error: io::Error,
}

impl UnreadShell {
    pub fn new(file: ShellFile, path: PathBuf, error: io::Error) -> Self {
        Self { file, path, error }
    }
}

impl fmt::Display for UnreadShell {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "the web root's {} was not read from {}: {}",
            self.file.name(),
            self.path.display(),
            self.error
        )
    }
}

impl Error for UnreadShell {}

// The marker a shell as read lacks: its start, or an end after its start.
#[derive(Clone, Copy, Debug)]
pub enum MissingMarker {
    Start,
    End,
}

// A shell as read with no place for a page's content: the file, and the marker it lacks.
#[derive(Debug)]
pub struct UnmarkedShell {
    file: ShellFile,
    missing: MissingMarker,
}

impl UnmarkedShell {
    pub fn new(file: ShellFile, missing: MissingMarker) -> Self {
        Self { file, missing }
    }

    pub fn missing(&self) -> MissingMarker {
        self.missing
    }
}

impl fmt::Display for UnmarkedShell {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let file = self.file;
        match self.missing {
            MissingMarker::Start => write!(
                formatter,
                "the web root's {} holds no {}",
                file.name(),
                file.start_marker()
            ),
            MissingMarker::End => write!(
                formatter,
                "the web root's {} holds no {} after its {}",
                file.name(),
                file.end_marker(),
                file.start_marker()
            ),
        }
    }
}

impl Error for UnmarkedShell {}

// The read that fills a page, failed, named by its page.
#[derive(Debug)]
pub enum ContentFault {
    Share(ReadFailure),
    Gallery(GalleryFailure),
}

impl ContentFault {
    pub fn file(&self) -> ShellFile {
        match self {
            Self::Share(_) => ShellFile::Index,
            Self::Gallery(_) => ShellFile::Gallery,
        }
    }
}

impl fmt::Display for ContentFault {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Share(failure) => write!(formatter, "the shared roadmap was not read: {failure}"),
            Self::Gallery(failure) => write!(formatter, "the gallery was not read: {failure}"),
        }
    }
}

impl Error for ContentFault {}

// Why a page went out without its content, each cause once, the file named by the cause that holds it.
#[derive(Debug)]
pub enum PageFault {
    // Its read failed: its shell went out with its stand-in between the markers, or as read where it has none.
    ReadFailed {
        failure: ContentFault,
        stand_in: bool,
    },
    // Its shell lacked a marker, so it went out as read.
    Unmarked(UnmarkedShell),
    // Its shell lacked a marker and its read failed too, so it went out as read.
    UnmarkedAndReadFailed {
        missing: MissingMarker,
        failure: ContentFault,
    },
}

impl PageFault {
    pub fn failure(&self) -> Option<&ContentFault> {
        match self {
            Self::ReadFailed { failure, .. } | Self::UnmarkedAndReadFailed { failure, .. } => {
                Some(failure)
            }
            Self::Unmarked(_) => None,
        }
    }
}

impl fmt::Display for PageFault {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ReadFailed {
                failure,
                stand_in: false,
            } => write!(
                formatter,
                "{failure}, so {} went out as read",
                failure.file().name()
            ),
            Self::ReadFailed {
                failure,
                stand_in: true,
            } => write!(
                formatter,
                "{failure}, so {} went out saying it didn't load",
                failure.file().name()
            ),
            Self::Unmarked(unmarked) => write!(formatter, "{unmarked}, so it went out as read"),
            Self::UnmarkedAndReadFailed { missing, failure } => {
                let unmarked = UnmarkedShell::new(failure.file(), *missing);
                write!(
                    formatter,
                    "{unmarked}, and {failure}, so it went out as read"
                )
            }
        }
    }
}

impl Error for PageFault {}

// Why a page was not made at all: its shell was not read, and its read failed too or not.
#[derive(Debug)]
pub struct UnmadePage {
    unread: UnreadShell,
    failure: Option<ContentFault>,
}

impl UnmadePage {
    pub fn new(unread: UnreadShell, failure: Option<ContentFault>) -> Self {
        Self { unread, failure }
    }
}

impl fmt::Display for UnmadePage {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let unread = &self.unread;
        match &self.failure {
            None => write!(formatter, "{unread}"),
            Some(failure) => write!(formatter, "{unread}, and {failure}"),
        }
    }
}

impl Error for UnmadePage {}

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

impl From<ShareRefusal> for UnreadBody {
    fn from(refusal: ShareRefusal) -> Self {
        Self::NoRoom(refusal)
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

// Where a body stopped being what its door takes, for the log: serde's own words may quote what was sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BodyFault {
    kind: Category,
    line: usize,
    column: usize,
}

impl BodyFault {
    pub fn new(error: &serde_json::Error) -> Self {
        Self {
            kind: error.classify(),
            line: error.line(),
            column: error.column(),
        }
    }
}

impl fmt::Display for BodyFault {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let fault = match self.kind {
            Category::Io => "is not read past",
            Category::Syntax => "is no JSON from",
            Category::Data => "is not what the door takes at",
            Category::Eof => "ends early, at",
        };
        write!(
            formatter,
            "the body {fault} line {} column {}",
            self.line, self.column
        )
    }
}

// What an internal door answers in place of its success, each failure classed by its `code`.
#[derive(Debug)]
pub enum InternalError {
    Unauthorized,
    AccountId(IdError),
    Source(DomainIdError),
    Body(serde_json::Error),
    NameOrder(u64),
    FenceOrder(u64),
    Put(PutAccountFailure),
    Fence(FenceFailure),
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
            | Self::NameOrder(_)
            | Self::FenceOrder(_)
            | Self::Put(PutAccountFailure::Name(_)) => InternalCode::Invalid,
            Self::Fence(FenceFailure::Superseded { .. }) => InternalCode::FenceSuperseded,
            Self::Put(PutAccountFailure::Erased) => InternalCode::Erased,
            Self::NoSource(_) | Self::Describe(ReadFailure::NoSuchTree(_)) => {
                InternalCode::NoSource
            }
            Self::Fork(failure) => InternalCode::Fork(ForkCode::new(failure)),
            Self::Put(
                PutAccountFailure::Threads(_)
                | PutAccountFailure::Fenced
                | PutAccountFailure::Store(StoreFault::Transient(_)),
            )
            | Self::Fence(
                FenceFailure::Threads(_) | FenceFailure::Store(StoreFault::Transient(_)),
            )
            | Self::Engine(
                EngineFailure::Crowded { .. }
                | EngineFailure::Threads(_)
                | EngineFailure::Store(StoreFault::Transient(_)),
            )
            | Self::Describe(
                ReadFailure::Store(StoreFault::Transient(_))
                | ReadFailure::Account(StoredAccountError::Store(StoreFault::Transient(_))),
            ) => InternalCode::Busy,
            Self::Put(PutAccountFailure::Store(StoreFault::Fault(_)))
            | Self::Fence(FenceFailure::Store(StoreFault::Fault(_)))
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
            ) => InternalCode::Internal,
        }
    }

    // The failure as its line tells it: nothing a body said, which may be a roadmap's text in the wrong place.
    pub fn logged(&self) -> String {
        match self {
            Self::Body(error) => BodyFault::new(error).to_string(),
            Self::AccountId(_) => "the request names no account".to_owned(),
            Self::Source(_) => "the source is no tree id".to_owned(),
            Self::Unauthorized
            | Self::NameOrder(_)
            | Self::FenceOrder(_)
            | Self::Put(_)
            | Self::Fence(_)
            | Self::Engine(_)
            | Self::NoSource(_)
            | Self::Describe(_)
            | Self::Fork(_) => self.to_string(),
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
    NoSource,
    Erased,
    FenceSuperseded,
    Busy,
    Internal,
    Fork(ForkCode),
}

impl InternalCode {
    pub fn name(self) -> &'static str {
        match self {
            Self::Unauthorized => "unauthorized",
            Self::Invalid => "invalid",
            Self::NoSource => "no-source",
            Self::Erased => "erased",
            Self::FenceSuperseded => "fence-superseded",
            Self::Busy => "busy",
            Self::Internal => "internal",
            Self::Fork(code) => code.name(),
        }
    }

    pub fn status(self) -> StatusCode {
        match self {
            Self::Unauthorized => StatusCode::UNAUTHORIZED,
            Self::Invalid => StatusCode::BAD_REQUEST,
            Self::NoSource => StatusCode::NOT_FOUND,
            Self::Erased => StatusCode::GONE,
            Self::FenceSuperseded => StatusCode::CONFLICT,
            Self::Busy => StatusCode::SERVICE_UNAVAILABLE,
            Self::Internal => StatusCode::INTERNAL_SERVER_ERROR,
            Self::Fork(code) => code.status(),
        }
    }

    pub fn outcome(self) -> Outcome {
        match self {
            Self::Unauthorized
            | Self::Invalid
            | Self::NoSource
            | Self::Erased
            | Self::FenceSuperseded => Outcome::Refused,
            Self::Busy => Outcome::Transient,
            Self::Internal => Outcome::Fault,
            Self::Fork(code) => code.outcome(),
        }
    }
}

// A fork's failure as both its doors answer it, the apps' REST route and the sign-up plant: one code, status and outcome.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ForkCode {
    NoSource,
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

impl ForkCode {
    pub fn new(failure: &ForkFailure) -> ForkCode {
        match failure {
            ForkFailure::Refused(CallRefusal::Own(ForkError::NoSuchTree { .. })) => Self::NoSource,
            ForkFailure::Refused(CallRefusal::Own(ForkError::NotARoot { .. })) => Self::NotARoot,
            ForkFailure::Refused(CallRefusal::Own(ForkError::TreeIdTaken { .. })) => Self::IdTaken,
            ForkFailure::Refused(CallRefusal::Own(ForkError::OverCapacity { .. })) => Self::Cap,
            ForkFailure::Refused(CallRefusal::Own(ForkError::SourceMoved { .. })) => {
                Self::SourceMoved
            }
            ForkFailure::Refused(CallRefusal::Own(ForkError::CopyGone { .. })) => Self::CopyGone,
            ForkFailure::Refused(CallRefusal::RequestConflict) => Self::RequestConflict,
            ForkFailure::Refused(CallRefusal::TooLarge) => Self::TooLarge,
            ForkFailure::Stored(_) => Self::ForkFailed,
            ForkFailure::Crowded { .. }
            | ForkFailure::Refused(CallRefusal::RequestRunning)
            | ForkFailure::Call(
                CallFailure::Declined
                | CallFailure::Unserved(_)
                | CallFailure::Exchanges { .. }
                | CallFailure::Call(
                    CallError::Transient(StoreFault::Transient(_)) | CallError::Fenced,
                ),
            )
            | ForkFailure::Store(StoreFault::Transient(_))
            | ForkFailure::Account(StoredAccountError::Store(StoreFault::Transient(_))) => {
                Self::Busy
            }
            ForkFailure::Refused(CallRefusal::Own(ForkError::NotGranted))
            | ForkFailure::Call(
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
            ) => Self::Internal,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::NoSource => "no-source",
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
            Self::NoSource => StatusCode::NOT_FOUND,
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

    pub fn outcome(self) -> Outcome {
        match self {
            Self::NoSource
            | Self::NotARoot
            | Self::IdTaken
            | Self::Cap
            | Self::SourceMoved
            | Self::CopyGone
            | Self::RequestConflict
            | Self::TooLarge => Outcome::Refused,
            Self::ForkFailed => Outcome::Failed,
            Self::Busy => Outcome::Transient,
            Self::Internal => Outcome::Fault,
        }
    }
}

// How a door's failure is told: the sender's to mend, ours for good, a moment's to pass, or ours to report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Refused,
    Failed,
    Transient,
    Fault,
}

impl Outcome {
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
    Card(String),
    Body(serde_json::Error),
    CopyId(DomainIdError),
    CopyTitle(TextError),
    Request(DomainIdError),
    KeyNotText,
    RequestsDiffer { body: String, header: String },
    NoRequest,
    SignedOut,
    ContentType { sent: Option<String> },
}

impl SentError {
    // The refusal as its line tells it: nothing a body said, which may be a roadmap's text in the wrong place.
    pub fn logged(&self) -> String {
        match self {
            Self::Body(error) => BodyFault::new(error).to_string(),
            Self::CopyId(_) => "the copy's id is no tree id".to_owned(),
            Self::Request(_) => "the request id is not one".to_owned(),
            Self::RequestsDiffer { .. } => {
                "the body's requestId and the Idempotency-Key name two requests".to_owned()
            }
            Self::Tree(_)
            | Self::Card(_)
            | Self::CopyTitle(_)
            | Self::KeyNotText
            | Self::NoRequest
            | Self::SignedOut
            | Self::ContentType { .. } => self.to_string(),
        }
    }
}

impl fmt::Display for SentError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Tree(sent) => write!(formatter, "no such tree: {sent} is no tree id"),
            Self::Card(sent) => write!(
                formatter,
                "no such card: {sent} is no tree id followed by .png"
            ),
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
            Self::ContentType { sent: None } => write!(
                formatter,
                "a fork is sent as JSON, with Content-Type: application/json; got no Content-Type"
            ),
            Self::ContentType { sent: Some(sent) } => write!(
                formatter,
                "a fork is sent as JSON, with Content-Type: application/json; got {sent}"
            ),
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
        logged: String,
    },
    NotARoot {
        place: Parent,
        root: TreeId,
        sentence: String,
    },
    Failed {
        status: StatusCode,
        code: &'static str,
        cause: String,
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
    pub const FAILED: &str = "the roadmap service failed for good, and the failure is reported: sending it again answers the same";
    pub const FAULT: &str = "the roadmap service failed, and the failure is reported";

    pub fn refused(status: StatusCode, code: &'static str, refusal: &dyn fmt::Display) -> Self {
        Self::Refused {
            status,
            code,
            sentence: refusal.to_string(),
            logged: refusal.to_string(),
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

    pub fn outcome(&self) -> Outcome {
        match self {
            Self::Refused { .. } | Self::NotARoot { .. } => Outcome::Refused,
            Self::Failed { .. } => Outcome::Failed,
            Self::Busy { .. } => Outcome::Transient,
            Self::Fault { .. } => Outcome::Fault,
        }
    }

    pub fn status(&self) -> StatusCode {
        match self {
            Self::Refused { status, .. } | Self::Failed { status, .. } => *status,
            Self::NotARoot { .. } => StatusCode::CONFLICT,
            Self::Busy { .. } => StatusCode::SERVICE_UNAVAILABLE,
            Self::Fault { .. } => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    pub fn code(&self) -> &'static str {
        match self {
            Self::Refused { code, .. } | Self::Failed { code, .. } => code,
            Self::NotARoot { .. } => "not-a-root",
            Self::Busy { .. } => "busy",
            Self::Fault { .. } => "internal",
        }
    }

    pub fn sentence(&self) -> &str {
        match self {
            Self::Refused { sentence, .. } | Self::NotARoot { sentence, .. } => sentence,
            Self::Failed { .. } => Self::FAILED,
            Self::Busy { .. } => Self::BUSY,
            Self::Fault { .. } => Self::FAULT,
        }
    }

    // One line for the operation it ended, at the level its outcome takes: a failure's reaches Sentry.
    pub fn log(&self, operation: &'static str, micros: u128) {
        let status = self.status().as_u16();
        let outcome = self.outcome();
        match outcome {
            Outcome::Refused => {
                tracing::info!(operation, outcome = outcome.name(), status, micros, error = %self);
            }
            Outcome::Transient => {
                tracing::warn!(operation, outcome = outcome.name(), status, micros, error = %self);
            }
            Outcome::Failed | Outcome::Fault => {
                tracing::error!(operation, outcome = outcome.name(), status, micros, error = %self);
            }
        }
    }
}

// As its line tells it.
impl fmt::Display for ApiError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused { logged, .. } => formatter.write_str(logged),
            Self::NotARoot { sentence, .. } => formatter.write_str(sentence),
            Self::Failed { cause, .. } | Self::Busy { cause } | Self::Fault { cause } => {
                formatter.write_str(cause)
            }
        }
    }
}

impl Error for ApiError {}

impl From<SentError> for ApiError {
    fn from(error: SentError) -> Self {
        let (status, code) = match &error {
            SentError::Tree(_) => (StatusCode::NOT_FOUND, "no-such-tree"),
            SentError::Card(_) => (StatusCode::NOT_FOUND, "no-such-card"),
            SentError::Body(_) => (StatusCode::BAD_REQUEST, "bad-body"),
            SentError::CopyId(_) => (StatusCode::BAD_REQUEST, "bad-id"),
            SentError::CopyTitle(_) => (StatusCode::BAD_REQUEST, "bad-title"),
            SentError::Request(_)
            | SentError::KeyNotText
            | SentError::RequestsDiffer { .. }
            | SentError::NoRequest => (StatusCode::BAD_REQUEST, "bad-request-id"),
            SentError::SignedOut => (StatusCode::UNAUTHORIZED, "unauthenticated"),
            SentError::ContentType { .. } => {
                (StatusCode::UNSUPPORTED_MEDIA_TYPE, "bad-content-type")
            }
        };

        Self::Refused {
            status,
            code,
            sentence: error.to_string(),
            logged: error.logged(),
        }
    }
}

// No room to hold it, or a service that stops, passes in a moment; a body too long or broken off is its sender's to mend.
impl From<UnreadBody> for ApiError {
    fn from(unread: UnreadBody) -> Self {
        match unread {
            UnreadBody::TooLong { .. } => {
                Self::refused(StatusCode::PAYLOAD_TOO_LARGE, "bad-body", &unread)
            }
            UnreadBody::BrokenOff(_) => Self::refused(StatusCode::BAD_REQUEST, "bad-body", &unread),
            UnreadBody::NoRoom(_) | UnreadBody::Stopping => Self::busy(&unread),
        }
    }
}

impl From<AppInadmissible> for ApiError {
    fn from(inadmissible: AppInadmissible) -> Self {
        match inadmissible {
            AppInadmissible::Unnamed | AppInadmissible::Malformed => {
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
            AskError::Cursor { .. } => Self::refused(StatusCode::BAD_REQUEST, "bad-cursor", &error),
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

impl From<UnmadePage> for ApiError {
    fn from(unmade: UnmadePage) -> Self {
        Self::fault(&unmade)
    }
}

// The fork's failure by its one classification (`ForkCode`); a non-root also names where it hangs.
impl From<ForkFailure> for ApiError {
    fn from(failure: ForkFailure) -> Self {
        let code = ForkCode::new(&failure);
        let ForkFailure::Refused(CallRefusal::Own(ForkError::NotARoot { tree, place, root })) =
            failure
        else {
            return match code.outcome() {
                Outcome::Refused => Self::refused(code.status(), code.name(), &failure),
                Outcome::Failed => Self::Failed {
                    status: code.status(),
                    code: code.name(),
                    cause: failure.to_string(),
                },
                Outcome::Transient => Self::busy(&failure),
                Outcome::Fault => Self::fault(&failure),
            };
        };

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
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use actions::errors::StoredFailure;
    use axum::http::{HeaderMap, HeaderValue};
    use domain::errors::{Capacity, CopyId};
    use domain::ids::{AccountId as DomainAccount, RequestId, StepId};
    use serde_json::{Value, json};
    use sync_server::errors::{FaultCause, TransientCause};

    use super::*;
    use crate::internal::routes::InternalDoor;
    use crate::internal::routes::signup_forks::SignupForkIn;
    use crate::public::routes::fork_tree::ForkTreeIn;
    use crate::public::routes::{AppRoute, ErrorOut};
    use crate::telemetry::CapturedLines;

    #[test]
    fn a_title_in_the_wrong_place_is_told_to_its_sender_and_never_logged() {
        let captured = CapturedLines::new();
        let _installed = captured.install();
        let title = br#""Learn to sail""#;
        let mut json = HeaderMap::new();
        json.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));

        let as_body = ApiError::from(ForkTreeIn::new(&json, title).err().unwrap());
        let as_id = ForkTreeIn::new(&json, br#"{"id": "Learn to sail"}"#).unwrap();
        let as_id = ApiError::from(as_id.asked(TreeId::derived(1)).err().unwrap());
        let planted = serde_json::from_slice::<SignupForkIn>(title).map_err(InternalError::Body);
        let planted = planted.err().unwrap();
        let cut_short = serde_json::from_slice::<SignupForkIn>(b"{").map_err(InternalError::Body);
        let source = TreeId::new("Learn to sail").map_err(InternalError::Source);

        let told = [
            as_body.sentence().to_owned(),
            as_id.sentence().to_owned(),
            planted.to_string(),
        ];
        let began = Instant::now();
        AppRoute::ForkTree.answer(began, Err(as_body));
        AppRoute::ForkTree.answer(began, Err(as_id));
        InternalDoor::PlantSignupFork.answer(began, Err(planted));
        InternalDoor::PlantSignupFork.answer(began, Err(cut_short.err().unwrap()));
        InternalDoor::PlantSignupFork.answer(began, Err(source.err().unwrap()));

        let captured = captured.lines();
        let logged: Vec<Value> = captured
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap()["error"].take())
            .collect();
        assert_eq!(told.map(|told| told.contains("Learn to sail")), [true; 3]);
        assert_eq!(
            logged,
            [
                "the body is not what the door takes at line 1 column 15",
                "the copy's id is no tree id",
                "the body is not what the door takes at line 1 column 15",
                "the body ends early, at line 1 column 1",
                "the source is no tree id",
            ]
        );
    }

    #[test]
    fn both_fork_doors_tell_each_failure_by_one_code_status_and_outcome() {
        let failures = || {
            let tree = |id: u64| TreeId::derived(id);
            let transient = || {
                StoreFault::Transient(TransientCause::Connection(AdapterReport::new(
                    "postgres", "Big lag",
                )))
            };
            let fault = || {
                StoreFault::Fault(FaultCause::Adapter(AdapterReport::new(
                    "postgres",
                    "Big outage",
                )))
            };
            let request = RequestId::new("fork-1").unwrap();
            [
                ForkFailure::from(ForkError::NoSuchTree { tree: tree(1) }),
                ForkFailure::from(ForkError::NotARoot {
                    tree: tree(2),
                    place: Parent::new(tree(1), StepId::new("big-task").unwrap()),
                    root: tree(1),
                }),
                ForkFailure::from(ForkError::TreeIdTaken {
                    tree: tree(0xb1),
                    id: CopyId::Asked,
                }),
                ForkFailure::from(ForkError::OverCapacity {
                    source: tree(1),
                    capacity: Capacity::Steps,
                    count: 600,
                    max: 500,
                }),
                ForkFailure::from(ForkError::SourceMoved { tree: tree(1) }),
                ForkFailure::from(ForkError::CopyGone { tree: tree(0xb1) }),
                ForkFailure::Stored(StoredFailure::new(request, Some("forbidden"))),
                ForkFailure::Refused(CallRefusal::RequestConflict),
                ForkFailure::Refused(CallRefusal::TooLarge),
                ForkFailure::Crowded { most: 1 },
                ForkFailure::Refused(CallRefusal::RequestRunning),
                ForkFailure::Call(CallFailure::Unserved(EngineRefusal::QueueFull)),
                ForkFailure::Call(CallFailure::Exchanges { most: 16 }),
                ForkFailure::Call(CallFailure::Call(CallError::Transient(transient()))),
                ForkFailure::Store(transient()),
                ForkFailure::Account(StoredAccountError::Store(transient())),
                ForkFailure::from(ForkError::NotGranted),
                ForkFailure::Call(CallFailure::Caller(DomainAccount::new("John/Doe"))),
                ForkFailure::Call(CallFailure::Call(CallError::Transient(fault()))),
                ForkFailure::Call(CallFailure::Call(CallError::Unrecorded {
                    fault: fault(),
                    recording: Box::new(fault()),
                })),
                ForkFailure::Store(fault()),
                ForkFailure::Account(StoredAccountError::Store(fault())),
            ]
        };

        let rest: Vec<(u16, &str, &str)> = failures()
            .map(|failure| {
                let error = ApiError::from(failure);
                (
                    error.status().as_u16(),
                    error.code(),
                    error.outcome().name(),
                )
            })
            .into_iter()
            .collect();
        let plant: Vec<(u16, &str, &str)> = failures()
            .map(|failure| {
                let code = InternalError::Fork(failure).code();
                (code.status().as_u16(), code.name(), code.outcome().name())
            })
            .into_iter()
            .collect();
        let [_, not_a_root, ..] = failures();
        let not_a_root = serde_json::to_value(ErrorOut::from(&ApiError::from(not_a_root))).unwrap();

        assert_eq!(
            rest,
            [
                (404, "no-source", "refused"),
                (409, "not-a-root", "refused"),
                (409, "id-taken", "refused"),
                (409, "cap", "refused"),
                (409, "source-moved", "refused"),
                (409, "copy-gone", "refused"),
                (409, "fork-failed", "failed"),
                (409, "request-conflict", "refused"),
                (409, "too-large", "refused"),
                (503, "busy", "transient"),
                (503, "busy", "transient"),
                (503, "busy", "transient"),
                (503, "busy", "transient"),
                (503, "busy", "transient"),
                (503, "busy", "transient"),
                (503, "busy", "transient"),
                (500, "internal", "fault"),
                (500, "internal", "fault"),
                (500, "internal", "fault"),
                (500, "internal", "fault"),
                (500, "internal", "fault"),
                (500, "internal", "fault"),
            ]
        );
        assert_eq!(plant, rest);
        assert_eq!(
            not_a_root,
            json!({
                "error": "t_0000000000000002 hangs from step big-task of t_0000000000000001: fork its root t_0000000000000001, which copies it too",
                "code": "not-a-root",
                "parent": {"tree": "t_0000000000000001", "step": "big-task"},
                "root": "t_0000000000000001",
            })
        );
    }
}

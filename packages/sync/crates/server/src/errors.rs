use std::any::Any;
use std::error::Error;
use std::fmt;
use std::future::{self, Future};
use std::panic::{self, AssertUnwindSafe};
use std::pin::pin;
use std::task::Poll;

use sync_core::digest::RegistryFingerprint;
use sync_core::errors::{
    AccountNameError, CanonicalError, CursorError, ForeignDeclaration, FoundId, FoundName,
    JsonError, RecordError, RefFieldError, StampError,
};
use sync_core::id::{AccountId, RecordId, ReplicaId, ScopeKey, ScopeRef};
use sync_core::jcs::Canonical;
use sync_core::limits::{ADMISSION_READS, ByteCount, ENGINE_QUEUE, HELLO_RESPONSE_MAX_BYTES};
use sync_core::seq::{FenceOrder, IntentNumber, Seq};

use crate::admission::lifecycle::{ScopeEvent, ScopeLife};
use crate::ports::product::BindingPart;
use crate::ports::store::{Epoch, RowAddress};
use crate::refusal::Refusal;

// A store's failure in the engine's classes: transient, which the caller retries, or a fault.
#[derive(Debug, PartialEq)]
pub enum StoreFault {
    Transient(TransientCause),
    Fault(FaultCause),
}

#[derive(Debug, PartialEq)]
pub enum TransientCause {
    Deadlock(AdapterReport),
    Serialization(AdapterReport),
    LockTimeout(AdapterReport),
    Connection(AdapterReport),
    Pool(AdapterReport),
    Resources(AdapterReport),
    Shutdown(AdapterReport),
    Contended { contended: Vec<AccountId> },
    Moved { scopes: Vec<ScopeKey> },
    // A builder's answer that scopes its plan read moved since: no attempt is made again, and its caller plans anew.
    Declined { scopes: Vec<ScopeKey> },
    // A write of an engine whose epoch the store no longer holds: it was rotated or imported since.
    EpochChanged { held: Epoch, stored: Epoch },
}

#[derive(Debug, PartialEq)]
pub enum FaultCause {
    StatementTimeout(AdapterReport),
    Adapter(AdapterReport),
    RowUnproven {
        row: Box<RowAddress>,
        type_name: Box<str>,
        column: &'static str,
        error: Box<CanonicalError>,
    },
    RowNotJson {
        row: Box<RowAddress>,
        type_name: Box<str>,
        error: JsonError,
    },
    RowMisplaced {
        row: Box<RowAddress>,
        type_name: Box<str>,
        named_type: Option<Box<str>>,
        named_id: Option<Canonical>,
    },
    RowMiscounted {
        row: Box<RowAddress>,
        type_name: Box<str>,
        column: &'static str,
        stored: Option<u64>,
        named: Option<u64>,
    },
    RowUndecodable {
        row: Box<RowAddress>,
        type_name: Box<str>,
        error: RecordError,
    },
    Clock(StampError),
    UndeclaredEffect {
        scope: Box<ScopeKey>,
    },
    UnconfinedRead {
        scope: Box<ScopeKey>,
    },
    UndeclaredOwnScope {
        scope: Box<ScopeRef>,
    },
    UnnamedOwnScope {
        scope: Box<ScopeRef>,
    },
    TreeTypeDiscovered {
        type_name: Box<str>,
    },
    TreelessTypeDiscovered {
        type_name: Box<str>,
    },
    OverlaylessTypeDiscovered {
        type_name: Box<str>,
        field: Box<str>,
    },
    OverlaylessTypeOwnerWide {
        type_name: Box<str>,
        field: Box<str>,
    },
    ScopedRefOwnerWide {
        type_name: Box<str>,
        field: Box<str>,
        named: Box<str>,
    },
    RefField(RefFieldError),
    MisbuiltEffect(RecordError),
    ForeignEffect(Box<ForeignDeclaration>),
    ForeignRow(Box<ForeignDeclaration>),
    ForeignRead(Box<ForeignDeclaration>),
    CounterBelowAlive {
        scope: Box<ScopeKey>,
        type_name: Box<str>,
        counter: u64,
        alive: u64,
    },
    GoverningIdNoTree {
        id: Box<RecordId>,
    },
    ScopeTransition {
        scope: Box<ScopeKey>,
        from: ScopeLife,
        event: ScopeEvent,
    },
    ErasedAlive {
        scope: Box<ScopeKey>,
    },
    Panicked(Panic),
}

// What a store's adapter said of a failure: its name and its words, such as a SQLSTATE.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdapterReport {
    adapter: &'static str,
    detail: Box<str>,
}

impl AdapterReport {
    pub fn new(adapter: &'static str, detail: &str) -> Self {
        Self {
            adapter,
            detail: detail.into(),
        }
    }

    pub fn adapter(&self) -> &'static str {
        self.adapter
    }

    pub fn detail(&self) -> &str {
        &self.detail
    }
}

impl fmt::Display for AdapterReport {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.adapter, self.detail)
    }
}

// A panic caught where it is a failure like any other: what it said, when it said anything.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Panic {
    message: Option<Box<str>>,
}

impl Panic {
    // A message may quote a value of any size, and a log line takes its start.
    pub const MAX_CHARS: usize = 500;

    pub fn new(payload: &(dyn Any + Send)) -> Self {
        let literal = payload.downcast_ref::<&str>().copied();
        let message = literal.or_else(|| payload.downcast_ref::<String>().map(String::as_str));
        Self {
            message: message.map(|message| message.chars().take(Self::MAX_CHARS).collect()),
        }
    }

    // Work run to its end or to a panic, its failure then; all it held, an open transaction included, is dropped first.
    pub async fn catch<T, E: From<Self>>(work: impl Future<Output = Result<T, E>>) -> Result<T, E> {
        let mut work = pin!(work);
        let caught = future::poll_fn(|context| {
            let polled = panic::catch_unwind(AssertUnwindSafe(|| work.as_mut().poll(context)));
            match polled {
                Ok(polled) => polled,
                Err(payload) => Poll::Ready(Err(E::from(Self::new(&*payload)))),
            }
        });
        caught.await
    }
}

impl fmt::Display for Panic {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.message {
            Some(message) => write!(formatter, "a panic: {message}"),
            None => formatter.write_str("a panic without a message"),
        }
    }
}

impl StoreFault {
    // A failure of the adapter's own, in its error's words: a store's, or a product's under the product's name.
    pub fn adapter(adapter: &'static str, error: &dyn Error) -> Self {
        let report = AdapterReport::new(adapter, &error.to_string());
        Self::Fault(FaultCause::Adapter(report))
    }

    // A read asked by a declaration of another registry than the store's, which every read port refuses alike.
    pub fn foreign_read(foreign: ForeignDeclaration) -> Self {
        Self::Fault(FaultCause::ForeignRead(Box::new(foreign)))
    }
}

impl From<Panic> for StoreFault {
    fn from(panic: Panic) -> Self {
        Self::Fault(FaultCause::Panicked(panic))
    }
}

impl fmt::Display for StoreFault {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Transient(TransientCause::Deadlock(report)) => {
                write!(formatter, "transient deadlock ({report})")
            }
            Self::Transient(TransientCause::Serialization(report)) => {
                write!(formatter, "transient serialization failure ({report})")
            }
            Self::Transient(TransientCause::LockTimeout(report)) => {
                write!(formatter, "transient lock timeout ({report})")
            }
            Self::Transient(TransientCause::Connection(report)) => {
                write!(formatter, "transient connection failure ({report})")
            }
            Self::Transient(TransientCause::Pool(report)) => {
                write!(formatter, "transient pool exhaustion ({report})")
            }
            Self::Transient(TransientCause::Resources(report)) => {
                write!(
                    formatter,
                    "transient shortage of a shared resource ({report})"
                )
            }
            Self::Transient(TransientCause::Shutdown(report)) => {
                write!(formatter, "transient shutdown ({report})")
            }
            Self::Transient(TransientCause::Contended { contended }) => {
                let owners: Vec<&str> = contended.iter().map(AccountId::as_str).collect();
                write!(
                    formatter,
                    "transient contention ({} attempts each met a held owner gate: {})",
                    contended.len(),
                    owners.join(", ")
                )
            }
            Self::Transient(TransientCause::Moved { scopes }) => {
                let scopes: Vec<&str> = scopes.iter().map(ScopeKey::as_str).collect();
                write!(
                    formatter,
                    "transient moves ({ADMISSION_READS} attempts each read scopes beside heads that moved by \
                     their end; under the last: {})",
                    scopes.join(", ")
                )
            }
            Self::Transient(TransientCause::Declined { scopes }) => {
                let scopes: Vec<&str> = scopes.iter().map(ScopeKey::as_str).collect();
                write!(
                    formatter,
                    "transient decline (its builder found scopes moved since its plan read them: {})",
                    scopes.join(", ")
                )
            }
            Self::Transient(TransientCause::EpochChanged { held, stored }) => write!(
                formatter,
                "transient epoch change (the engine serves under epoch {}, the store holds {})",
                held.as_str(),
                stored.as_str()
            ),
            Self::Fault(FaultCause::StatementTimeout(report)) => {
                write!(formatter, "fault: statement timeout ({report})")
            }
            Self::Fault(FaultCause::Adapter(report)) => write!(formatter, "fault: {report}"),
            Self::Fault(FaultCause::RowUnproven {
                row,
                type_name,
                column,
                error,
            }) => write!(
                formatter,
                "fault: the stored {type_name} row {} in {} holds a {column} that is {error}",
                FoundId::new(row.key().id().canonical()),
                row.scope()
            ),
            Self::Fault(FaultCause::RowNotJson {
                row,
                type_name,
                error,
            }) => write!(
                formatter,
                "fault: the stored {type_name} row {} in {} is not JSON: {error}",
                FoundId::new(row.key().id().canonical()),
                row.scope()
            ),
            Self::Fault(FaultCause::RowMisplaced {
                row,
                type_name,
                named_type,
                named_id,
            }) => write!(
                formatter,
                "fault: the stored {type_name} row {} in {} names another record: t {}, id {}",
                FoundId::new(row.key().id().canonical()),
                row.scope(),
                named_type.as_deref().map_or("absent".to_string(), |name| FoundName::new(name)
                    .to_string()),
                named_id.as_ref().map_or("absent".to_string(), |id| FoundId::new(id).to_string())
            ),
            Self::Fault(FaultCause::RowMiscounted {
                row,
                type_name,
                column,
                stored,
                named,
            }) => write!(
                formatter,
                "fault: the stored {type_name} row {} in {} has {column} {} and its text has {}",
                FoundId::new(row.key().id().canonical()),
                row.scope(),
                stored.map_or("absent".to_string(), |count| count.to_string()),
                named.map_or("absent".to_string(), |count| count.to_string())
            ),
            Self::Fault(FaultCause::RowUndecodable {
                row,
                type_name,
                error,
            }) => write!(
                formatter,
                "fault: the stored {type_name} row {} in {} is no {type_name} record: {error}",
                FoundId::new(row.key().id().canonical()),
                row.scope()
            ),
            Self::Fault(FaultCause::Clock(error)) => {
                write!(formatter, "fault: the server clock cannot tick: {error}")
            }
            Self::Fault(FaultCause::UndeclaredEffect { scope }) => write!(
                formatter,
                "fault: the product's effects reach {scope}, which its rules and command never declared"
            ),
            Self::Fault(FaultCause::UnconfinedRead { scope }) => write!(
                formatter,
                "fault: the product asked to read {scope}, which its intent neither names nor declared"
            ),
            Self::Fault(FaultCause::UndeclaredOwnScope { scope }) => write!(
                formatter,
                "fault: a builder named {scope} among its caller's own scopes, which only a declared product or an overlay is"
            ),
            Self::Fault(FaultCause::UnnamedOwnScope { scope }) => write!(
                formatter,
                "fault: the product read {scope} as its caller's own, which its builder's `Initial::Scope::own` does not name"
            ),
            Self::Fault(FaultCause::TreeTypeDiscovered { type_name }) => write!(
                formatter,
                "fault: discovery asked for every one of the caller's own {type_name} rows, a type of trees, which it reads only by id"
            ),
            Self::Fault(FaultCause::TreelessTypeDiscovered { type_name }) => write!(
                formatter,
                "fault: discovery asked for the caller's own {type_name} rows in his trees, a type no tree holds"
            ),
            Self::Fault(FaultCause::OverlaylessTypeDiscovered { type_name, field }) => write!(
                formatter,
                "fault: discovery asked for the caller's own {type_name} rows by their {field} in his overlays, a type no overlay holds"
            ),
            Self::Fault(FaultCause::OverlaylessTypeOwnerWide { type_name, field }) => write!(
                formatter,
                "fault: a read across an owner's overlays asked for {type_name} rows by their {field}, a type no overlay holds"
            ),
            Self::Fault(FaultCause::ScopedRefOwnerWide {
                type_name,
                field,
                named,
            }) => write!(
                formatter,
                "fault: a read across an owner's overlays asked for {type_name} rows by their {field}, whose {named} ids name a record within one scope only"
            ),
            Self::Fault(FaultCause::RefField(error)) => write!(formatter, "fault: {error}"),
            Self::Fault(FaultCause::MisbuiltEffect(error)) => write!(
                formatter,
                "fault: the product built an effect its record's type cannot hold: {error}"
            ),
            Self::Fault(FaultCause::ForeignEffect(foreign)) => write!(
                formatter,
                "fault: the product built a {} effect under the registry {}, not the engine's {}",
                foreign.name(),
                foreign.foreign_registry(),
                foreign.registry()
            ),
            Self::Fault(FaultCause::ForeignRow(foreign)) => write!(
                formatter,
                "fault: a {} row built under the registry {} met a store of {}",
                foreign.name(),
                foreign.foreign_registry(),
                foreign.registry()
            ),
            Self::Fault(FaultCause::ForeignRead(foreign)) => write!(
                formatter,
                "fault: {} rows were asked for by a declaration of the registry {}, not the store's {}",
                foreign.name(),
                foreign.foreign_registry(),
                foreign.registry()
            ),
            Self::Fault(FaultCause::CounterBelowAlive {
                scope,
                type_name,
                counter,
                alive,
            }) => write!(
                formatter,
                "fault: {scope} counts {counter} alive {type_name} records, fewer than the {alive} this admission found alive"
            ),
            Self::Fault(FaultCause::GoverningIdNoTree { id }) => write!(
                formatter,
                "fault: the governing id {} names no tree, so no tree scope can be made for it",
                FoundId::new(id.canonical())
            ),
            Self::Fault(FaultCause::ScopeTransition { scope, from, event }) => write!(
                formatter,
                "fault: {scope} is {}, and the scope machine takes no {} from {}",
                from.name(),
                event.name(),
                from.name()
            ),
            Self::Fault(FaultCause::ErasedAlive { scope }) => write!(
                formatter,
                "fault: {scope} is alive as its owner's erasure purges it, and its readers have not heard it die"
            ),
            Self::Fault(FaultCause::Panicked(panic)) => write!(formatter, "fault: {panic}"),
        }
    }
}

impl Error for StoreFault {}

// The sessions did not say who a request is served as: transient, while they restart or are unreachable, or a fault.
#[derive(Debug, PartialEq)]
pub enum CredentialsFault {
    Transient(AdapterReport),
    Fault(AdapterReport),
}

impl fmt::Display for CredentialsFault {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Transient(report) => {
                write!(
                    formatter,
                    "transient: the sessions did not resolve a token ({report})"
                )
            }
            Self::Fault(report) => {
                write!(
                    formatter,
                    "fault: the sessions did not resolve a token ({report})"
                )
            }
        }
    }
}

impl Error for CredentialsFault {}

// The service's sessions did not keep the replica a session pushed as: it ended, or keeping it failed.
#[derive(Debug, PartialEq)]
pub enum SessionReplicaFault {
    Adapter(AdapterReport),
    Panicked(Panic),
}

impl From<Panic> for SessionReplicaFault {
    fn from(panic: Panic) -> Self {
        Self::Panicked(panic)
    }
}

impl fmt::Display for SessionReplicaFault {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Adapter(report) => {
                write!(formatter, "the session did not keep its replica ({report})")
            }
            Self::Panicked(panic) => {
                write!(formatter, "the session did not keep its replica ({panic})")
            }
        }
    }
}

impl Error for SessionReplicaFault {}

// Why a text is no store's epoch: D-18 bounds it to 1 to `Epoch::MAX_BYTES` that `jcs` prints unescaped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EpochError {
    Empty,
    TooLong { bytes: usize },
    Escaped { character: char },
}

impl fmt::Display for EpochError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => formatter.write_str("an empty text is no epoch"),
            Self::TooLong { bytes } => write!(
                formatter,
                "an epoch of {bytes} bytes is longer than {}",
                Epoch::MAX_BYTES
            ),
            Self::Escaped { character } => write!(
                formatter,
                "an epoch holds U+{:04X}, which jcs escapes",
                u32::from(*character)
            ),
        }
    }
}

impl Error for EpochError {}

// A boot read whose resume mark lies past the seq the boot reads as of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PositionError {
    as_of: Seq,
    mark: Seq,
}

impl PositionError {
    pub fn new(as_of: Seq, mark: Seq) -> Self {
        Self { as_of, mark }
    }
}

impl fmt::Display for PositionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "a boot as of seq {} cannot resume after seq {}",
            self.as_of.get(),
            self.mark.get()
        )
    }
}

impl Error for PositionError {}

// Why a pull body is not a pull request, every one answered `400 malformed`.
#[derive(Clone, Debug, PartialEq)]
pub enum PullRequestError {
    NotJson(JsonError),
    NotScopes,
    NotAScope { at: usize },
    TooManyScopes { count: usize, max: usize },
}

impl fmt::Display for PullRequestError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotJson(error) => write!(formatter, "the pull body is not JSON: {error}"),
            Self::NotScopes => formatter.write_str("the pull body is not exactly {scopes: [...]}"),
            Self::NotAScope { at } => write!(
                formatter,
                "scopes[{at}] is not exactly {{scope: string, cursor: string or null}}"
            ),
            Self::TooManyScopes { count, max } => {
                write!(formatter, "the pull names {count} scopes, more than {max}")
            }
        }
    }
}

impl Error for PullRequestError {}

// Why a message a live socket's client sent is no frame of a client, so it is ignored.
#[derive(Clone, Debug, PartialEq)]
pub enum ClientFrameError {
    NotText,
    NotJson(JsonError),
    NoOp,
    NotScopes,
    ScopeTooLong { bytes: usize, max: usize },
}

impl fmt::Display for ClientFrameError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotText => formatter.write_str("the message is binary, and a frame is a text"),
            Self::NotJson(error) => write!(formatter, "the frame is not JSON: {error}"),
            Self::NoOp => formatter.write_str("the frame's op is none of sub, unsub and ping"),
            Self::NotScopes => {
                formatter.write_str("the frame's scopes are not an array of strings")
            }
            Self::ScopeTooLong { bytes, max } => write!(
                formatter,
                "the frame names a scope of {bytes} bytes, whose answer may not fit a frame past {max}"
            ),
        }
    }
}

impl Error for ClientFrameError {}

// Why the hub opens no more live sockets for a client, by whose bound it meets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LiveRefusal {
    Process { max: usize },
    Client { max: usize },
    Anonymous { max: usize },
}

impl fmt::Display for LiveRefusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Process { max } => {
                write!(
                    formatter,
                    "the process holds {max} live sockets, as many as it may"
                )
            }
            Self::Client { max } => {
                write!(
                    formatter,
                    "its client holds {max} live sockets, as many as one may"
                )
            }
            Self::Anonymous { max } => write!(
                formatter,
                "anonymous clients hold {max} live sockets, as many as they may together"
            ),
        }
    }
}

impl Error for LiveRefusal {}

// Why a push body is not a push request: over its count of intents, `413`, or misshapen, `400 malformed`.
#[derive(Clone, Debug, PartialEq)]
pub enum PushRequestError {
    NotJson(JsonError),
    NotAPush,
    NotAReplica,
    NotAnAccount,
    NotAnAck,
    NotIntents,
    NotAnIntent { at: usize },
    TooManyIntents { count: usize, max: usize },
}

impl fmt::Display for PushRequestError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotJson(error) => write!(formatter, "the push body is not JSON: {error}"),
            Self::NotAPush => formatter
                .write_str("the push body is not exactly {account, ackThrough, intents, replica}"),
            Self::NotAReplica => formatter.write_str("the push's replica is no replica id"),
            Self::NotAnAccount => formatter.write_str("the push's account is not a string"),
            Self::NotAnAck => {
                formatter.write_str("the push's ackThrough is not a safe integer from 0 on")
            }
            Self::NotIntents => formatter.write_str("the push's intents are not an array"),
            Self::NotAnIntent { at } => write!(
                formatter,
                "intents[{at}] is not an object whose n is a safe integer from 1 on"
            ),
            Self::TooManyIntents { count, max } => {
                write!(formatter, "the push sends {count} intents, more than {max}")
            }
        }
    }
}

impl Error for PushRequestError {}

// Why a pull answers a scope `reset`: the cursor it sent, read against the scope's head.
#[derive(Clone, Debug, PartialEq)]
pub enum ResetCause {
    Undecodable(CursorError),
    UndeclaredType,
    OtherEpoch { epoch: Box<str> },
    Ahead { cursor: Seq, head: Seq },
}

impl fmt::Display for ResetCause {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Undecodable(error) => write!(formatter, "the cursor is undecodable: {error}"),
            Self::UndeclaredType => formatter
                .write_str("the cursor's key names a type which the registry does not declare"),
            Self::OtherEpoch { epoch } => write!(
                formatter,
                "the cursor is of another epoch than the store's, {epoch:?}"
            ),
            Self::Ahead { cursor, head } => write!(
                formatter,
                "the cursor stands at seq {}, past the scope's seq {}",
                cursor.get(),
                head.get()
            ),
        }
    }
}

impl Error for ResetCause {}

// Why an endpoint gave no answer: a store or the sessions failed it, or it panicked; its door answers `503`.
#[derive(Debug, PartialEq)]
pub enum ActionFault {
    Store(StoreFault),
    Credentials(CredentialsFault),
    Panicked(Panic),
}

impl ActionFault {
    // Whether the same request may be served in a moment, with nothing to mend first.
    pub fn is_transient(&self) -> bool {
        match self {
            Self::Store(StoreFault::Transient(_))
            | Self::Credentials(CredentialsFault::Transient(_)) => true,
            Self::Store(StoreFault::Fault(_))
            | Self::Credentials(CredentialsFault::Fault(_))
            | Self::Panicked(_) => false,
        }
    }
}

impl From<StoreFault> for ActionFault {
    fn from(fault: StoreFault) -> Self {
        Self::Store(fault)
    }
}

impl From<CredentialsFault> for ActionFault {
    fn from(fault: CredentialsFault) -> Self {
        Self::Credentials(fault)
    }
}

impl From<Panic> for ActionFault {
    fn from(panic: Panic) -> Self {
        Self::Panicked(panic)
    }
}

impl fmt::Display for ActionFault {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Store(fault) => write!(formatter, "the store failed the request: {fault}"),
            Self::Credentials(fault) => write!(formatter, "{fault}"),
            Self::Panicked(panic) => write!(formatter, "the request ended in {panic}"),
        }
    }
}

impl Error for ActionFault {}

// Work the engine's threads never began: as many wait for a turn as may, or the threads are closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EngineRefusal {
    QueueFull,
    Closed,
}

impl fmt::Display for EngineRefusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::QueueFull => {
                write!(
                    formatter,
                    "{ENGINE_QUEUE} already wait for the engine's threads"
                )
            }
            Self::Closed => formatter.write_str("the engine's threads are closed"),
        }
    }
}

impl Error for EngineRefusal {}

// Why a binding or an engine does not start: product and registry disagree, two registries meet, or a hello is too wide.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BindingError {
    UnboundCommand(Box<str>),
    UndeclaredCommand(Box<str>),
    UndeclaredProduct(&'static str),
    UnboundType {
        product: &'static str,
        type_name: Box<str>,
    },
    UnboundField {
        product: &'static str,
        type_name: &'static str,
        field: Box<str>,
    },
    UndeclaredType {
        product: &'static str,
        type_name: &'static str,
    },
    UndeclaredField {
        product: &'static str,
        type_name: &'static str,
        field: &'static str,
    },
    ForeignRegistry {
        store: Box<str>,
        foreign_registry: RegistryFingerprint,
        binding: Box<str>,
        registry: RegistryFingerprint,
    },
    ForeignPart {
        part: BindingPart,
        foreign_registry: RegistryFingerprint,
        registry: RegistryFingerprint,
    },
    WideHello {
        registry: Box<str>,
        widest: ByteCount,
    },
}

impl fmt::Display for BindingError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnboundCommand(name) => write!(
                formatter,
                "the registry declares the command {name:?}, which the product does not run"
            ),
            Self::UndeclaredCommand(name) => write!(
                formatter,
                "the product runs the command {name:?}, which its registry does not declare"
            ),
            Self::UndeclaredProduct(product) => {
                write!(formatter, "the registry declares no product {product:?}")
            }
            Self::UnboundType { product, type_name } => write!(
                formatter,
                "the registry declares a type {type_name:?}, which {product} does not decode"
            ),
            Self::UnboundField {
                product,
                type_name,
                field,
            } => write!(
                formatter,
                "the registry's {type_name:?} declares a field {field:?}, which {product} does not decode"
            ),
            Self::UndeclaredType { product, type_name } => write!(
                formatter,
                "the registry declares no type {type_name:?}, which {product} reads"
            ),
            Self::UndeclaredField {
                product,
                type_name,
                field,
            } => write!(
                formatter,
                "the registry's {type_name:?} declares no field {field:?}, which {product} reads"
            ),
            Self::ForeignRegistry {
                store,
                foreign_registry,
                binding,
                registry,
            } => write!(
                formatter,
                "the store reads rows under the registry {store:?} {foreign_registry} and the binding under \
                 {binding:?} {registry}: both read under one registry"
            ),
            Self::ForeignPart {
                part,
                foreign_registry,
                registry,
            } => write!(
                formatter,
                "the product's {part} part resolved its declarations under the registry {foreign_registry}, and its \
                 binding holds {registry}: every part resolves under the binding's registry"
            ),
            Self::WideHello { registry, widest } => write!(
                formatter,
                "the registry {registry:?} answers a hello of {} bytes at its widest, past \
                 HELLO_RESPONSE_MAX_BYTES ({})",
                widest.get(),
                HELLO_RESPONSE_MAX_BYTES.get()
            ),
        }
    }
}

impl Error for BindingError {}

// A refusal code no product of the registry declares.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProductCodeError {
    code: Box<str>,
}

impl ProductCodeError {
    pub fn new(code: &str) -> Self {
        Self { code: code.into() }
    }
}

impl fmt::Display for ProductCodeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{:?} is no refusal code a product of the registry declares",
            self.code
        )
    }
}

impl Error for ProductCodeError {}

// Why a product's rule or command stopped: its refusal, or a read of the store that failed.
#[derive(Debug, PartialEq)]
pub enum RuleError {
    Refused(Refusal),
    Store(StoreFault),
}

impl From<StoreFault> for RuleError {
    fn from(fault: StoreFault) -> Self {
        Self::Store(fault)
    }
}

impl From<Refusal> for RuleError {
    fn from(refusal: Refusal) -> Self {
        Self::Refused(refusal)
    }
}

// A field no rows are found by is the product's failure, never the intent's.
impl From<RefFieldError> for RuleError {
    fn from(error: RefFieldError) -> Self {
        Self::Store(StoreFault::Fault(FaultCause::RefField(error)))
    }
}

// A delta or a write entry its type cannot hold is the product's failure, never the intent's.
impl From<RecordError> for RuleError {
    fn from(error: RecordError) -> Self {
        Self::Store(StoreFault::Fault(FaultCause::MisbuiltEffect(error)))
    }
}

impl fmt::Display for RuleError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused(refusal) => {
                let code = refusal.code().name();
                let Some(detail) = refusal.detail() else {
                    return write!(formatter, "refused {code}");
                };
                let detail = Canonical::new(detail);
                write!(formatter, "refused {code} with detail {}", detail.as_str())
            }
            Self::Store(fault) => {
                write!(formatter, "a product's rule or command stopped: {fault}")
            }
        }
    }
}

impl Error for RuleError {}

// Why an admission gave no answer: a transient failure, a fault, or a replica out of step.
#[derive(Debug, PartialEq)]
pub enum AdmitError {
    Transient(StoreFault),
    Faulted {
        fault: StoreFault,
        count: FaultCount,
    },
    ReplicaForeign {
        replica: ReplicaId,
        bound_to: AccountId,
    },
    Forked {
        replica: ReplicaId,
        n: IntentNumber,
    },
    Gap {
        replica: ReplicaId,
        n: IntentNumber,
        last_n: IntentNumber,
    },
    Fenced,
    Erased,
}

// A fault's count on its replica's result row, or the failure that kept it from being counted.
#[derive(Debug, PartialEq)]
pub enum FaultCount {
    Counted(u64),
    Uncounted(Box<StoreFault>),
}

impl fmt::Display for AdmitError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Transient(fault) => {
                write!(
                    formatter,
                    "the admission rolled back and recorded nothing: {fault}"
                )
            }
            Self::Faulted {
                fault,
                count: FaultCount::Counted(faults),
            } => write!(
                formatter,
                "the admission faulted, {faults} time(s) so far: {fault}"
            ),
            Self::Faulted {
                fault,
                count: FaultCount::Uncounted(counting),
            } => write!(
                formatter,
                "the admission faulted ({fault}) and counting the fault failed too: {counting}"
            ),
            Self::ReplicaForeign { replica, bound_to } => write!(
                formatter,
                "the replica {} is bound to the account {}",
                replica.as_str(),
                bound_to.as_str()
            ),
            Self::Forked { replica, n } => write!(
                formatter,
                "the replica {} sent intent {} again, but no stored result matches it",
                replica.as_str(),
                n.get()
            ),
            Self::Gap { replica, n, last_n } => write!(
                formatter,
                "the replica {} sent intent {} after its last admitted intent {}",
                replica.as_str(),
                n.get(),
                last_n.get()
            ),
            Self::Fenced => formatter.write_str(
                "the caller's account is fenced: nothing of it is admitted until its fence is released",
            ),
            Self::Erased => {
                formatter.write_str("the caller's account is erased: nothing of it is admitted")
            }
        }
    }
}

impl Error for AdmitError {}

// Why a server-origin call gave no answer: an admit failed transient, or faulted unrecorded; earlier parts stand.
#[derive(Debug, PartialEq)]
pub enum CallError {
    Transient(StoreFault),
    Unrecorded {
        fault: StoreFault,
        recording: Box<StoreFault>,
    },
    Fenced,
}

impl CallError {
    pub(crate) fn new(error: AdmitError) -> Self {
        match error {
            AdmitError::Transient(fault) => Self::Transient(fault),
            AdmitError::Faulted {
                fault,
                count: FaultCount::Uncounted(recording),
            } => Self::Unrecorded { fault, recording },
            AdmitError::Faulted {
                count: FaultCount::Counted(_),
                ..
            } => unreachable!("a call's first fault is its answer"),
            AdmitError::ReplicaForeign { .. }
            | AdmitError::Forked { .. }
            | AdmitError::Gap { .. } => unreachable!("no replica sends a call"),
            AdmitError::Fenced => Self::Fenced,
            AdmitError::Erased => unreachable!("an erased account's call is answered `internal`"),
        }
    }
}

impl fmt::Display for CallError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Transient(fault) => {
                write!(
                    formatter,
                    "an admit of the call failed, and those before it stand: {fault}"
                )
            }
            Self::Unrecorded { fault, recording } => write!(
                formatter,
                "an admit of the call faulted, and those before it stand: {fault}; recording the fault failed too: {recording}"
            ),
            Self::Fenced => formatter.write_str(
                "the caller's account is fenced, and those admits before it stand: \
                 nothing more of it is admitted until its fence is released",
            ),
        }
    }
}

impl Error for CallError {}

// Why a write of an account did not open: the account is fenced or erased, or the store failed.
#[derive(Debug, PartialEq)]
pub enum OpenError {
    Fenced,
    Erased,
    Store(StoreFault),
}

impl From<StoreFault> for OpenError {
    fn from(fault: StoreFault) -> Self {
        Self::Store(fault)
    }
}

impl fmt::Display for OpenError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Fenced => formatter.write_str(
                "the account is fenced: no write of it opens until its fence is released",
            ),
            Self::Erased => formatter.write_str("the account is erased: no write of it opens"),
            Self::Store(fault) => write!(formatter, "{fault}"),
        }
    }
}

impl Error for OpenError {}

// Why an account was not named: a name no store keeps, an account fenced or erased, or the store failed.
#[derive(Debug, PartialEq)]
pub enum PutAccountError {
    Name(AccountNameError),
    Fenced,
    Erased,
    Store(StoreFault),
}

impl From<AccountNameError> for PutAccountError {
    fn from(error: AccountNameError) -> Self {
        Self::Name(error)
    }
}

impl From<OpenError> for PutAccountError {
    fn from(error: OpenError) -> Self {
        match error {
            OpenError::Fenced => Self::Fenced,
            OpenError::Erased => Self::Erased,
            OpenError::Store(fault) => Self::Store(fault),
        }
    }
}

impl From<StoreFault> for PutAccountError {
    fn from(fault: StoreFault) -> Self {
        Self::Store(fault)
    }
}

impl fmt::Display for PutAccountError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Name(error) => write!(formatter, "the account is not named: {error}"),
            Self::Fenced => formatter.write_str(
                "the account is fenced: it is named no more until its fence is released",
            ),
            Self::Erased => formatter.write_str("the account is erased: it is named no more"),
            Self::Store(fault) => write!(formatter, "the account is not named: {fault}"),
        }
    }
}

impl Error for PutAccountError {}

// Why a fence was not asked: one at its order or a later one was raised or released before it, or the store failed.
#[derive(Debug, PartialEq)]
pub enum FenceError {
    Superseded { sent: FenceOrder, kept: FenceOrder },
    Store(StoreFault),
}

impl From<StoreFault> for FenceError {
    fn from(fault: StoreFault) -> Self {
        Self::Store(fault)
    }
}

impl From<Panic> for FenceError {
    fn from(panic: Panic) -> Self {
        Self::Store(StoreFault::from(panic))
    }
}

impl fmt::Display for FenceError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Superseded { sent, kept } => write!(
                formatter,
                "the fence of order {} is not raised: the account's fence was raised or released at order {} already",
                sent.get(),
                kept.get()
            ),
            Self::Store(fault) => write!(formatter, "the fence is not asked: {fault}"),
        }
    }
}

impl Error for FenceError {}

#[cfg(test)]
mod tests {
    use std::panic::panic_any;

    use sync_core::cursor::{Cursor, CursorKey};
    use sync_core::declarations::registry::Registry;
    use sync_core::json::Json;
    use sync_core::row::Row;

    use super::*;
    use crate::live::frame::ClientFrame;
    use crate::pages::{PullRequest, Resume};
    use crate::push::PushRequest;
    use crate::refusal::RefusalCode;

    #[test]
    fn a_call_names_the_fault_that_stopped_it_apart_from_the_one_that_kept_it_unrecorded() {
        let first = AdapterReport::new("synthetic store", "storing a row failed");
        let second = AdapterReport::new("synthetic store", "storing a part failed");
        let fault = StoreFault::Fault(FaultCause::Adapter(first));
        let recording = StoreFault::Transient(TransientCause::Connection(second));

        let unrecorded = CallError::new(AdmitError::Faulted {
            fault,
            count: FaultCount::Uncounted(Box::new(recording)),
        });

        assert_eq!(
            unrecorded.to_string(),
            "an admit of the call faulted, and those before it stand: fault: synthetic store: storing a row failed; recording the fault failed too: transient connection failure (synthetic store: storing a part failed)"
        );
    }

    #[tokio::test]
    async fn a_panic_is_the_failure_of_its_work_and_says_what_the_panic_said() {
        let finished = Panic::catch(async { Ok::<_, StoreFault>("Big task") }).await;
        let said = Panic::catch(async { panic!("no such card") }).await;
        let counted = Panic::catch(async { panic!("card {} of 3", 4) }).await;
        let quoting = Panic::catch(async { panic!("no card {}", "a".repeat(1_000)) }).await;
        let silent = Panic::catch(async { panic_any(4) }).await;

        let failures: [Result<(), StoreFault>; 4] = [said, counted, quoting, silent];
        assert_eq!(finished, Ok("Big task"));
        assert_eq!(
            failures.map(|failure| failure.unwrap_err().to_string()),
            [
                "fault: a panic: no such card".to_string(),
                "fault: a panic: card 4 of 3".to_string(),
                format!("fault: a panic: no card {}", "a".repeat(492)),
                "fault: a panic without a message".to_string(),
            ]
        );
    }

    #[test]
    fn what_is_told_of_a_refused_body_cursor_or_row_holds_none_of_its_words() {
        let document = include_bytes!("../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
        let epoch = Epoch::new("Epoch one").unwrap();

        let body = br#"{"Had tea.":1,"Had tea.":2}"#;
        let other_epoch = Cursor::live("Had tea.", Seq::ZERO, None);
        let card = RecordId::new(&Json::String("card0001".into())).unwrap();
        let other_type = Cursor::live(
            "Epoch one",
            Seq::ZERO,
            Some(CursorKey::new("Had tea.", card)),
        );
        let reset = |cursor: Cursor| {
            let resumed = Resume::new(&registry, Some(&cursor.encode()), &epoch, Seq::ZERO);
            resumed.unwrap_err().to_string()
        };
        let row = br#"{"t":"card","id":"card0001","f":{"title":"Had tea."},"seq":1,"rc":1,"ru":1}"#;
        let row = Json::parse(row).unwrap();

        let told = [
            PushRequest::new(body, 1).unwrap_err().to_string(),
            PullRequest::new(body, 1).unwrap_err().to_string(),
            ClientFrame::new(body).unwrap_err().to_string(),
            reset(other_epoch),
            reset(other_type),
            Row::decode(&registry, &row).unwrap_err().to_string(),
        ];

        assert_eq!(
            told,
            [
                "the push body is not JSON: the key at byte 14 is one its object already has",
                "the pull body is not JSON: the key at byte 14 is one its object already has",
                "the frame is not JSON: the key at byte 14 is one its object already has",
                r#"the cursor is of another epoch than the store's, "Epoch one""#,
                "the cursor's key names a type which the registry does not declare",
                "f.title: a string is not a register [value, stamp]",
            ]
        );
    }

    #[test]
    fn a_rule_error_names_its_refusal_with_any_detail_and_the_fault_of_its_read() {
        let detail = Json::String("the probe's rules arrive with admission".into());
        let report = AdapterReport::new("memory", "a commit panicked and left the tables poisoned");
        let errors = [
            RuleError::Refused(Refusal::new(RefusalCode::NotFound)),
            RuleError::Refused(Refusal::new(RefusalCode::Internal).with_detail(detail)),
            RuleError::Store(StoreFault::Fault(FaultCause::Adapter(report))),
        ];

        let messages = errors.map(|error| error.to_string());

        assert_eq!(
            messages,
            [
                "refused not-found",
                r#"refused internal with detail "the probe's rules arrive with admission""#,
                "a product's rule or command stopped: fault: memory: a commit panicked and left the tables poisoned",
            ]
        );
    }
}

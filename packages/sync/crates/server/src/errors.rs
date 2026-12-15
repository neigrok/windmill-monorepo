use std::error::Error;
use std::fmt;

use sync_core::errors::{CursorError, JsonError, RecordError, StampError};
use sync_core::id::{AccountId, RecordId, ReplicaId, ScopeKey};
use sync_core::jcs::Canonical;
use sync_core::seq::{IntentNumber, Seq};

use crate::admission::lifecycle::{ScopeEvent, ScopeLife};
use crate::ports::store::RowAddress;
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
    Shutdown(AdapterReport),
    Contended { contended: Vec<AccountId> },
}

#[derive(Debug, PartialEq)]
pub enum FaultCause {
    StatementTimeout(AdapterReport),
    Adapter(AdapterReport),
    RowNotJson {
        row: Box<RowAddress>,
        type_name: Box<str>,
        error: JsonError,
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
    MisbuiltEffect(RecordError),
    ForeignEffect {
        type_name: Box<str>,
    },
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
            Self::Fault(FaultCause::StatementTimeout(report)) => {
                write!(formatter, "fault: statement timeout ({report})")
            }
            Self::Fault(FaultCause::Adapter(report)) => write!(formatter, "fault: {report}"),
            Self::Fault(FaultCause::RowNotJson {
                row,
                type_name,
                error,
            }) => write!(
                formatter,
                "fault: the stored {type_name} row {} in {} is not JSON: {error}",
                row.key().id().canonical().as_str(),
                row.scope()
            ),
            Self::Fault(FaultCause::RowUndecodable {
                row,
                type_name,
                error,
            }) => write!(
                formatter,
                "fault: the stored {type_name} row {} in {} is no {type_name} record: {error}",
                row.key().id().canonical().as_str(),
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
            Self::Fault(FaultCause::MisbuiltEffect(error)) => write!(
                formatter,
                "fault: the product built an effect its record's type cannot hold: {error}"
            ),
            Self::Fault(FaultCause::ForeignEffect { type_name }) => write!(
                formatter,
                "fault: the product built a {type_name} effect under another registry than the engine's"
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
                id.canonical().as_str()
            ),
            Self::Fault(FaultCause::ScopeTransition { scope, from, event }) => write!(
                formatter,
                "fault: {scope} is {}, and the scope machine takes no {} from {}",
                from.name(),
                event.name(),
                from.name()
            ),
        }
    }
}

impl Error for StoreFault {}

// The service's sessions failed to answer, so a request cannot learn who it is served as.
#[derive(Debug, PartialEq)]
pub struct CredentialsFault {
    report: AdapterReport,
}

impl CredentialsFault {
    pub fn new(report: AdapterReport) -> Self {
        Self { report }
    }

    pub fn report(&self) -> &AdapterReport {
        &self.report
    }
}

impl fmt::Display for CredentialsFault {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "the sessions did not resolve a token ({})",
            self.report
        )
    }
}

impl Error for CredentialsFault {}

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

// Why a pull answers a scope `reset`: the cursor it sent, read against the scope's head.
#[derive(Clone, Debug, PartialEq)]
pub enum ResetCause {
    Undecodable(CursorError),
    UndeclaredType(Box<str>),
    OtherEpoch { cursor: Box<str>, epoch: Box<str> },
    Ahead { cursor: Seq, head: Seq },
}

impl fmt::Display for ResetCause {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Undecodable(error) => write!(formatter, "the cursor is undecodable: {error}"),
            Self::UndeclaredType(name) => {
                write!(
                    formatter,
                    "the cursor's key names {name}, a type the registry does not declare"
                )
            }
            Self::OtherEpoch { cursor, epoch } => {
                write!(
                    formatter,
                    "the cursor is of epoch {cursor}, the store's is {epoch}"
                )
            }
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

// Why an endpoint gave no answer: a store or the sessions failed it, which its door answers `503`.
#[derive(Debug, PartialEq)]
pub enum ActionFault {
    Store(StoreFault),
    Credentials(CredentialsFault),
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

impl fmt::Display for ActionFault {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Store(fault) => write!(formatter, "the store failed the request: {fault}"),
            Self::Credentials(fault) => write!(formatter, "{fault}"),
        }
    }
}

impl Error for ActionFault {}

// A product whose commands and registry disagree, found when its binding is built.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BindingError {
    UnboundCommand(Box<str>),
    UndeclaredCommand(Box<str>),
    UnboundBeforePull(Box<[Box<str>]>),
    ForeignRegistry { store: Box<str>, binding: Box<str> },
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
            Self::UnboundBeforePull(names) => write!(
                formatter,
                "the registry declares the beforePull commands {names:?}, which nothing runs: a pull \
                 would serve their scopes' pages without them"
            ),
            Self::ForeignRegistry { store, binding } => write!(
                formatter,
                "the store reads rows under one load of a registry ({store:?}) and the binding under \
                 another ({binding:?}): one load is shared by both"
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

// Why an admission gave no answer, by §6.6: a transient failure, a fault, or a replica out of step.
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
        }
    }
}

impl Error for AdmitError {}

// Why a server-origin call gave no answer, by §6.6: an admit of it failed transient, or faulted and the
// fault could not be recorded. The parts stored before that admit stand.
#[derive(Debug, PartialEq)]
pub enum CallError {
    Transient(StoreFault),
    Unrecorded {
        fault: StoreFault,
        recording: Box<StoreFault>,
    },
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
        }
    }
}

impl Error for CallError {}

#[cfg(test)]
mod tests {
    use sync_core::json::Json;

    use super::*;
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

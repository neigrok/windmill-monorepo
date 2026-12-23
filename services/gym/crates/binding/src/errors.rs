use std::error::Error;
use std::fmt;

use domain::errors::{IdError, Reason, Refusal as DomainRefusal, ValueError};
use sync_core::declarations::registry::Registry;
use sync_core::errors::{JsonError, RegistryError};
use sync_core::json::ObjectBuilder;
use sync_server::errors::{
    AdapterReport, BindingError, FaultCause, ProductCodeError, RuleError, StoreFault,
};
use sync_server::ports::store::RowAddress;
use sync_server::refusal::{ProductCode, Refusal, RefusalCode};

use crate::declarations::GymLink;

// Why gym does not bind: the registry is not one gym reads or names what gym does not run, or the seeds do not read.
#[derive(Debug)]
pub enum BindError {
    NotJson(JsonError),
    Registry(RegistryError),
    NoType(&'static str),
    NoField {
        type_name: &'static str,
        field: &'static str,
    },
    UndecodedType(Box<str>),
    UndecodedField {
        type_name: &'static str,
        field: Box<str>,
    },
    Link(GymLink),
    Binding(BindingError),
    Code(ProductCodeError),
    Seeds(SeedError),
}

impl fmt::Display for BindError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotJson(error) => write!(formatter, "the registry is not JSON: {error}"),
            Self::Registry(error) => write!(formatter, "the registry does not load: {error}"),
            Self::NoType(type_name) => write!(
                formatter,
                "the registry declares no type {type_name:?}, which gym reads"
            ),
            Self::NoField { type_name, field } => write!(
                formatter,
                "the registry's {type_name:?} declares no field {field:?}, which gym reads"
            ),
            Self::UndecodedType(type_name) => write!(
                formatter,
                "the registry declares a type {type_name:?}, which gym does not decode"
            ),
            Self::UndecodedField { type_name, field } => write!(
                formatter,
                "the registry's {type_name:?} declares a field {field:?}, which gym does not decode"
            ),
            Self::Link(link) => write!(
                formatter,
                "the registry's {:?} field {:?} is not {} {:?}, by which gym finds records",
                link.gym_type().name(),
                link.field(),
                link.read().words(),
                link.target().name()
            ),
            Self::Binding(error) => write!(formatter, "{error}"),
            Self::Code(error) => write!(formatter, "{error}"),
            Self::Seeds(error) => write!(formatter, "the seed movements: {error}"),
        }
    }
}

impl Error for BindError {}

impl From<BindingError> for BindError {
    fn from(error: BindingError) -> Self {
        Self::Binding(error)
    }
}

impl From<ProductCodeError> for BindError {
    fn from(error: ProductCodeError) -> Self {
        Self::Code(error)
    }
}

impl From<SeedError> for BindError {
    fn from(error: SeedError) -> Self {
        Self::Seeds(error)
    }
}

// Why the list of seed movements does not read: the movement at `line`, counted from one, and what of it is wrong.
#[derive(Debug)]
pub enum SeedError {
    NotJson(JsonError),
    NotAList,
    Member { line: usize, member: &'static str },
    Id { line: usize, error: IdError },
    Value { line: usize, error: ValueError },
}

impl fmt::Display for SeedError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotJson(error) => write!(formatter, "not JSON: {error}"),
            Self::NotAList => formatter.write_str("not a list of movements"),
            Self::Member { line, member } => write!(
                formatter,
                "movement {line} has no {member} a movement can have"
            ),
            Self::Id { line, error } => write!(formatter, "movement {line}: {error}"),
            Self::Value { line, error } => write!(formatter, "movement {line}: {error}"),
        }
    }
}

impl Error for SeedError {}

// A record the domain does not take: a register it needs is unset, or holds what no gym record can hold.
#[derive(Clone, Debug, PartialEq)]
pub enum CodecError {
    Unset {
        row: RowAddress,
        record: &'static str,
        register: &'static str,
    },
    Unread {
        row: RowAddress,
        record: &'static str,
        register: &'static str,
        held: &'static str,
    },
}

impl fmt::Display for CodecError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unset {
                row,
                record,
                register,
            } => write!(
                formatter,
                "{} {record} {}: {register} is unset, which gym needs",
                row.scope().as_str(),
                row.key().id().canonical().as_str()
            ),
            Self::Unread {
                row,
                record,
                register,
                held,
            } => write!(
                formatter,
                "{} {record} {}: {register} holds {held}, which gym does not read there",
                row.scope().as_str(),
                row.key().id().canonical().as_str()
            ),
        }
    }
}

impl Error for CodecError {}

impl From<CodecError> for StoreFault {
    fn from(error: CodecError) -> Self {
        let report = AdapterReport::new("gym", &error.to_string());
        StoreFault::Fault(FaultCause::Adapter(report))
    }
}

impl From<CodecError> for RuleError {
    fn from(error: CodecError) -> Self {
        RuleError::Store(StoreFault::from(error))
    }
}

// The wire codes gym answers its refusals by, each declared by the registry, resolved when it binds.
pub struct WireRefusals {
    payload_conflict: ProductCode,
    session_finished: ProductCode,
    session_open: ProductCode,
    session_overlap: ProductCode,
    unknown_exercise: ProductCode,
    bad_instant: ProductCode,
    proposal_settled: ProductCode,
    proposal_superseded: ProductCode,
    message_final: ProductCode,
    plan_logged: ProductCode,
}

impl WireRefusals {
    pub fn new(registry: &Registry) -> Result<Self, BindError> {
        Ok(Self {
            payload_conflict: ProductCode::new(registry, Reason::WorkoutHeld.code())?,
            session_finished: ProductCode::new(registry, Reason::WorkoutFinished.code())?,
            session_open: ProductCode::new(registry, Reason::WorkoutOpen.code())?,
            session_overlap: ProductCode::new(registry, Reason::WORKOUT_OVERLAP)?,
            unknown_exercise: ProductCode::new(registry, Reason::UnknownMovement.code())?,
            bad_instant: ProductCode::new(registry, Reason::BadInstant.code())?,
            proposal_settled: ProductCode::new(registry, Reason::PROPOSAL_SETTLED)?,
            proposal_superseded: ProductCode::new(registry, Reason::PROPOSAL_SUPERSEDED)?,
            message_final: ProductCode::new(registry, Reason::MessageFinal.code())?,
            plan_logged: ProductCode::new(registry, Reason::PLAN_LOGGED)?,
        })
    }

    // The protocol's reason alone: the domain's words stay on the server.
    pub fn refusal(&self, refusal: &DomainRefusal) -> Refusal {
        match refusal.reason() {
            Reason::Invalid => Refusal::new(RefusalCode::Invalid),
            Reason::UnknownRecord => Refusal::new(RefusalCode::UnknownRecord),
            Reason::RecordDead => Refusal::new(RefusalCode::RecordDead),
            Reason::IdTaken => Refusal::new(RefusalCode::IdTaken),
            Reason::UnknownMovement => {
                Refusal::new(RefusalCode::Product(self.unknown_exercise.clone()))
            }
            Reason::BadInstant => Refusal::new(RefusalCode::Product(self.bad_instant.clone())),
            Reason::WorkoutFinished => {
                Refusal::new(RefusalCode::Product(self.session_finished.clone()))
            }
            Reason::WorkoutOpen => Refusal::new(RefusalCode::Product(self.session_open.clone())),
            Reason::WorkoutOverlap { crossed } => {
                let detail = ObjectBuilder::new().str("sessionId", crossed.as_str()).object();
                Refusal::new(RefusalCode::Product(self.session_overlap.clone())).with_detail(detail)
            }
            Reason::WorkoutHeld => self.repeat_differs(),
            Reason::PlanLogged(movement) => {
                let detail = ObjectBuilder::new().str("exerciseId", movement.as_str()).object();
                Refusal::new(RefusalCode::Product(self.plan_logged.clone())).with_detail(detail)
            }
            Reason::ProposalSettled { state } => {
                let detail = ObjectBuilder::new().str("state", state).object();
                Refusal::new(RefusalCode::Product(self.proposal_settled.clone()))
                    .with_detail(detail)
            }
            Reason::ProposalSuperseded(outdated) => {
                let detail = ObjectBuilder::new().str("reason", outdated.name()).object();
                Refusal::new(RefusalCode::Product(self.proposal_superseded.clone()))
                    .with_detail(detail)
            }
            Reason::MessageFinal => Refusal::new(RefusalCode::Product(self.message_final.clone())),
        }
    }

    // A repeat under an id that asks for something else than the first call did.
    pub fn repeat_differs(&self) -> Refusal {
        Refusal::new(RefusalCode::Product(self.payload_conflict.clone()))
    }

    // A register a write left unset is its sender's to mend; one that holds what no record can is a fault.
    pub fn written(&self, error: CodecError) -> RuleError {
        match error {
            CodecError::Unset {
                register: "exerciseId",
                ..
            } => RuleError::Refused(Refusal::new(RefusalCode::Product(
                self.unknown_exercise.clone(),
            ))),
            CodecError::Unset {
                record, register, ..
            } => RuleError::Refused(
                self.refusal(&DomainRefusal::MissingRegister { record, register }),
            ),
            CodecError::Unread { .. } => RuleError::from(error),
        }
    }
}

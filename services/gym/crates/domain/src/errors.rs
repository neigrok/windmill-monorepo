use std::error::Error;
use std::fmt;
use std::ops::RangeInclusive;

use crate::body::BodyWeight;
use crate::coach::{Message, MessageState, Tally, WeekInstant};
use crate::ids::{
    LogShareId, MessageId, MovementId, NoteId, RoutineId, RoutineProposalId, SetId, WorkoutId,
    WorkoutProposalId,
};
use crate::intent::ServerField;
use crate::movement::Step;
use crate::note::Note;
use crate::proposal::Outdated;
use crate::time::{Day, EpochMillis};
use crate::values::{Load, SetNumber};

// No error here holds what a person sent or stored: each tells the kind of thing it was and the bound it broke.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IdError {
    record: &'static str,
    length: RangeInclusive<usize>,
}

impl IdError {
    pub fn new(record: &'static str, length: RangeInclusive<usize>) -> IdError {
        IdError { record, length }
    }
}

impl fmt::Display for IdError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "a {} id is {} to {} of A-Z, a-z, 0-9, _ and -, and this one is not",
            self.record,
            self.length.start(),
            self.length.end()
        )
    }
}

impl Error for IdError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ValueError {
    NotFinite(&'static str),
    LoadBound,
    LoadCents,
    Range {
        quantity: &'static str,
        range: RangeInclusive<u32>,
    },
    Step,
    BodyWeight,
    Day,
    Instant,
    EditEmpty,
    Nul(&'static str),
    TextLength {
        text: &'static str,
        unit: &'static str,
        length: usize,
        range: RangeInclusive<usize>,
    },
}

impl fmt::Display for ValueError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ValueError::NotFinite(quantity) => {
                write!(
                    formatter,
                    "a {quantity} is a finite number, and this one is not"
                )
            }
            ValueError::LoadBound => write!(
                formatter,
                "a load lies within {} kg either way, and this one does not",
                Load::MAX_KG
            ),
            ValueError::LoadCents => {
                write!(
                    formatter,
                    "a load is whole cents of a kilogram, and this one is not"
                )
            }
            ValueError::Range { quantity, range } => write!(
                formatter,
                "{quantity} must be a whole number from {} to {}, and this one is not",
                range.start(),
                range.end()
            ),
            ValueError::Step => write!(
                formatter,
                "a movement's step is {} to {} kg, and this one is not",
                Step::MIN_KG,
                Step::MAX_KG
            ),
            ValueError::BodyWeight => write!(
                formatter,
                "a body weighs {} to {} kg, and this one does not",
                BodyWeight::MIN_KG,
                BodyWeight::MAX_KG
            ),
            ValueError::Day => {
                write!(
                    formatter,
                    "a day is one of the calendar's, written as 2026-01-31, and this one is not"
                )
            }
            ValueError::Instant => write!(
                formatter,
                "an instant is 1 to {} epoch milliseconds, and this one is not",
                EpochMillis::MAX.millis()
            ),
            ValueError::EditEmpty => {
                write!(
                    formatter,
                    "an edit names what it changes, and this one names nothing"
                )
            }
            ValueError::Nul(text) => {
                write!(
                    formatter,
                    "{text} holds no NUL character, and this one does"
                )
            }
            ValueError::TextLength {
                text,
                unit,
                length,
                range,
            } => write!(
                formatter,
                "{text} is {} to {} {unit}, and this one is {length}",
                range.start(),
                range.end()
            ),
        }
    }
}

impl Error for ValueError {}

// Why a message's calls or receipt are off the shape every client writes them in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShapeError {
    Id(IdError),
    Count,
    Week,
    Member { path: String },
    UnknownMember { path: String },
}

impl fmt::Display for ShapeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ShapeError::Id(error) => error.fmt(formatter),
            ShapeError::Count => {
                write!(
                    formatter,
                    "a tally counts from 0 to {}, and this one does not",
                    Tally::MAX_COUNT
                )
            }
            ShapeError::Week => write!(
                formatter,
                "a week is an instant from {} to {}, and this one is not",
                WeekInstant::RANGE.start(),
                WeekInstant::RANGE.end()
            ),
            ShapeError::Member { path } => write!(
                formatter,
                "{path} is missing or of another type than its shape gives it"
            ),
            ShapeError::UnknownMember { path } => {
                write!(formatter, "{path} holds a member its shape does not name")
            }
        }
    }
}

impl Error for ShapeError {}

// Why a reader's question about the log has no answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QueryError {
    RangeEmpty {
        from: EpochMillis,
        until: EpochMillis,
    },
    InstantPastEnd {
        at: EpochMillis,
    },
    Limit {
        limit: usize,
        bounds: RangeInclusive<usize>,
    },
}

impl fmt::Display for QueryError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            QueryError::RangeEmpty { from, until } => write!(
                formatter,
                "a range from {} until {} holds no instant",
                from.millis(),
                until.millis()
            ),
            QueryError::InstantPastEnd { at } => write!(
                formatter,
                "the log ends at {} at the latest, and {} is after it",
                EpochMillis::MAX.millis(),
                at.millis()
            ),
            QueryError::Limit { limit, bounds } => write!(
                formatter,
                "a page is {} to {} long, and {limit} is not",
                bounds.start(),
                bounds.end()
            ),
        }
    }
}

impl Error for QueryError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecordRef {
    Routine(RoutineId),
    Movement(MovementId),
    Note(NoteId),
    Workout(WorkoutId),
    RoutineProposal(RoutineProposalId),
    WorkoutProposal(WorkoutProposalId),
    Set(SetId),
    LogShare(LogShareId),
}

impl fmt::Display for RecordRef {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RecordRef::Routine(id) => write!(formatter, "routine {}", id.as_str()),
            RecordRef::Movement(id) => write!(formatter, "movement {}", id.as_str()),
            RecordRef::Note(id) => write!(formatter, "note {}", id.as_str()),
            RecordRef::Workout(id) => write!(formatter, "workout {}", id.as_str()),
            RecordRef::RoutineProposal(id) => {
                write!(formatter, "routine proposal {}", id.as_str())
            }
            RecordRef::WorkoutProposal(id) => {
                write!(formatter, "workout proposal {}", id.as_str())
            }
            RecordRef::Set(id) => write!(formatter, "set {}", id.as_str()),
            RecordRef::LogShare(id) => write!(formatter, "log link {}", id.as_str()),
        }
    }
}

// What a refusal tells whoever sent the write: the word the wire answers by, and the value it names beside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason<'a> {
    Invalid,
    UnknownRecord,
    RecordDead,
    IdTaken,
    UnknownMovement,
    BadInstant,
    WorkoutFinished,
    WorkoutOpen,
    WorkoutOverlap { crossed: &'a WorkoutId },
    WorkoutHeld,
    PlanLogged(&'a MovementId),
    ProposalSettled { state: &'static str },
    ProposalSuperseded(Outdated),
    MessageFinal,
}

impl Reason<'_> {
    // The words of the reasons that carry a value, for whoever resolves a word before there is a value.
    pub const WORKOUT_OVERLAP: &'static str = "session-overlap";
    pub const PLAN_LOGGED: &'static str = "plan-logged";
    pub const PROPOSAL_SETTLED: &'static str = "proposal-settled";
    pub const PROPOSAL_SUPERSEDED: &'static str = "proposal-superseded";

    pub fn code(self) -> &'static str {
        match self {
            Reason::Invalid => "invalid",
            Reason::UnknownRecord => "unknown-record",
            Reason::RecordDead => "record-dead",
            Reason::IdTaken => "id-taken",
            Reason::UnknownMovement => "unknown-exercise",
            Reason::BadInstant => "bad-instant",
            Reason::WorkoutFinished => "session-finished",
            Reason::WorkoutOpen => "session-open",
            Reason::WorkoutOverlap { .. } => Self::WORKOUT_OVERLAP,
            Reason::WorkoutHeld => "payload-conflict",
            Reason::PlanLogged(_) => Self::PLAN_LOGGED,
            Reason::ProposalSettled { .. } => Self::PROPOSAL_SETTLED,
            Reason::ProposalSuperseded(_) => Self::PROPOSAL_SUPERSEDED,
            Reason::MessageFinal => "message-final",
        }
    }
}

// Why a write is refused, one variant for each decision; `code` is the word the wire answers it by.
#[derive(Clone, Debug, PartialEq)]
pub enum Refusal {
    ServerField(ServerField),
    MissingRegister {
        record: &'static str,
        register: &'static str,
    },
    BlankName(RecordRef),
    LoadBound(ValueError),
    LoadFloor(MovementId),
    UnknownRecord(RecordRef),
    RecordDead(RecordRef),
    UnknownMovement(MovementId),

    RoutineEmpty(RoutineId),
    SchemeEmpty(MovementId),
    RoutineUncounted(RoutineId),
    RevisionSpent(ValueError),
    CreationKept(RoutineId),

    MovementEnded(MovementId),
    OverrideOfNothing(MovementId),
    OverrideNamesOwn(MovementId),

    WorkoutSent(WorkoutId),
    WorkoutFinished(WorkoutId),
    WorkoutOpen(WorkoutId),
    WorkoutOverlap {
        crossed: WorkoutId,
    },
    WorkoutHeld(WorkoutId),
    WorkoutIdTaken(WorkoutId),
    FinishBeforeStart {
        started_at: EpochMillis,
        finished_at: EpochMillis,
    },
    FinishAhead {
        finished_at: EpochMillis,
        now: EpochMillis,
    },
    FinishUndated {
        started_at: EpochMillis,
        landing: EpochMillis,
    },

    PlanUnguarded(WorkoutId),
    PlanAbsent(WorkoutId),
    PlanRenamed(WorkoutId),
    PlanRepeats(MovementId),
    PlanLogged(MovementId),

    SetRedated(SetId),
    SetNumberSpent(ValueError),
    SetOutsideWorkout {
        set: SetId,
        completed_at: EpochMillis,
        started_at: EpochMillis,
        finished_at: EpochMillis,
    },
    SetBeforeWorkout {
        completed_at: EpochMillis,
        started_at: EpochMillis,
    },
    SetNamedTwice(SetId),
    SetNumberTwice {
        movement: MovementId,
        number: SetNumber,
    },
    SetMovementChanged {
        set: SetId,
        held: MovementId,
        named: MovementId,
    },
    CorrectionEmpty(WorkoutId),

    ProposalSourceForeign,
    ProposalUnguarded(RecordRef),
    ProposalLines {
        count: usize,
        bounds: RangeInclusive<usize>,
    },
    ProposalDiffers,
    ProposalSettled {
        state: &'static str,
    },
    ProposalSuperseded(Outdated),

    LifterRegister(&'static str),
    QuestionLength {
        bytes: usize,
    },
    AnswerUnsigned(MessageId),
    MessageShape(ShapeError),
    MessageFinal {
        state: MessageState,
        register: &'static str,
    },

    WeighInAhead {
        day: Day,
        latest: Day,
    },

    IdTaken(RecordRef),
    EditRepeatDiffers(MovementId),
    ClockAhead {
        at: EpochMillis,
        now: EpochMillis,
    },
    NotesFull {
        count: usize,
    },
    ProposalChangesNothing(RoutineId),
    ProposalRemovesDiffer {
        unnamed: Vec<MovementId>,
        kept: Vec<MovementId>,
    },
    SetRefused {
        set: SetId,
        because: Box<Refusal>,
    },
    LogShareOver(LogShareId),
}

impl Refusal {
    pub fn code(&self) -> &'static str {
        self.reason().code()
    }

    // What decided it: of a set's in a batch, the set's own.
    pub fn cause(&self) -> &Refusal {
        let mut cause = self;
        while let Refusal::SetRefused { because, .. } = cause {
            cause = because;
        }
        cause
    }

    pub fn reason(&self) -> Reason<'_> {
        match self {
            Refusal::ServerField(_)
            | Refusal::MissingRegister { .. }
            | Refusal::BlankName(_)
            | Refusal::LoadBound(_)
            | Refusal::LoadFloor(_)
            | Refusal::RoutineEmpty(_)
            | Refusal::SchemeEmpty(_)
            | Refusal::RoutineUncounted(_)
            | Refusal::RevisionSpent(_)
            | Refusal::CreationKept(_)
            | Refusal::MovementEnded(_)
            | Refusal::OverrideOfNothing(_)
            | Refusal::OverrideNamesOwn(_)
            | Refusal::WorkoutSent(_)
            | Refusal::PlanUnguarded(_)
            | Refusal::PlanAbsent(_)
            | Refusal::PlanRenamed(_)
            | Refusal::PlanRepeats(_)
            | Refusal::SetRedated(_)
            | Refusal::SetNumberSpent(_)
            | Refusal::SetNamedTwice(_)
            | Refusal::SetNumberTwice { .. }
            | Refusal::SetMovementChanged { .. }
            | Refusal::CorrectionEmpty(_)
            | Refusal::NotesFull { .. }
            | Refusal::ProposalChangesNothing(_)
            | Refusal::ProposalRemovesDiffer { .. }
            | Refusal::ProposalSourceForeign
            | Refusal::ProposalUnguarded(_)
            | Refusal::ProposalLines { .. }
            | Refusal::ProposalDiffers
            | Refusal::LifterRegister(_)
            | Refusal::QuestionLength { .. }
            | Refusal::AnswerUnsigned(_)
            | Refusal::MessageShape(_) => Reason::Invalid,
            Refusal::UnknownRecord(_) => Reason::UnknownRecord,
            Refusal::RecordDead(_) => Reason::RecordDead,
            Refusal::UnknownMovement(_) => Reason::UnknownMovement,
            Refusal::WorkoutFinished(_) => Reason::WorkoutFinished,
            Refusal::WorkoutOpen(_) => Reason::WorkoutOpen,
            Refusal::WorkoutOverlap { crossed } => Reason::WorkoutOverlap { crossed },
            Refusal::WorkoutHeld(_) => Reason::WorkoutHeld,
            Refusal::WorkoutIdTaken(_)
            | Refusal::IdTaken(_)
            | Refusal::EditRepeatDiffers(_)
            | Refusal::LogShareOver(_) => Reason::IdTaken,
            Refusal::FinishBeforeStart { .. }
            | Refusal::FinishAhead { .. }
            | Refusal::FinishUndated { .. }
            | Refusal::SetOutsideWorkout { .. }
            | Refusal::ClockAhead { .. }
            | Refusal::SetBeforeWorkout { .. }
            | Refusal::WeighInAhead { .. } => Reason::BadInstant,
            Refusal::SetRefused { because, .. } => because.reason(),
            Refusal::PlanLogged(movement) => Reason::PlanLogged(movement),
            Refusal::ProposalSettled { state } => Reason::ProposalSettled { state },
            Refusal::ProposalSuperseded(outdated) => Reason::ProposalSuperseded(*outdated),
            Refusal::MessageFinal { .. } => Reason::MessageFinal,
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::ServerField(field) => write!(
                formatter,
                "the server alone writes {} of a {}",
                field.register(),
                field.record()
            ),
            Refusal::MissingRegister { record, register } => {
                write!(
                    formatter,
                    "a {record} is created with its {register}, and this one has none"
                )
            }
            Refusal::BlankName(record) => {
                write!(formatter, "the new name of {record} shows nothing")
            }
            Refusal::LoadBound(error)
            | Refusal::RevisionSpent(error)
            | Refusal::SetNumberSpent(error) => error.fmt(formatter),
            Refusal::LoadFloor(movement) => write!(
                formatter,
                "movement {} is loaded with 0 kg or more, and this load is below it",
                movement.as_str()
            ),
            Refusal::UnknownRecord(record) => write!(formatter, "the account holds no {record}"),
            Refusal::RecordDead(record) => write!(formatter, "{record} is deleted"),
            Refusal::UnknownMovement(movement) => {
                write!(
                    formatter,
                    "the account has no movement {}",
                    movement.as_str()
                )
            }

            Refusal::RoutineEmpty(routine) => {
                write!(
                    formatter,
                    "routine {} would hold no movement",
                    routine.as_str()
                )
            }
            Refusal::SchemeEmpty(movement) => write!(
                formatter,
                "the line of movement {} lists no set; an open line has no list",
                movement.as_str()
            ),
            Refusal::RoutineUncounted(routine) => {
                write!(
                    formatter,
                    "routine {} has no revision to count from",
                    routine.as_str()
                )
            }
            Refusal::CreationKept(routine) => {
                write!(
                    formatter,
                    "routine {} was already created once",
                    routine.as_str()
                )
            }

            Refusal::MovementEnded(movement) => {
                write!(
                    formatter,
                    "movement {} cannot be deleted",
                    movement.as_str()
                )
            }
            Refusal::OverrideOfNothing(movement) => write!(
                formatter,
                "movement {} is neither a seed nor the account's own, so nothing is laid over it",
                movement.as_str()
            ),
            Refusal::OverrideNamesOwn(movement) => write!(
                formatter,
                "movement {} is the account's own, which holds its name itself",
                movement.as_str()
            ),

            Refusal::WorkoutSent(workout) => write!(
                formatter,
                "workout {} is started or imported by its command, never sent",
                workout.as_str()
            ),
            Refusal::WorkoutFinished(workout) => {
                write!(formatter, "workout {} is over", workout.as_str())
            }
            Refusal::WorkoutOpen(workout) => {
                write!(formatter, "workout {} is open", workout.as_str())
            }
            Refusal::WorkoutOverlap { crossed } => {
                write!(formatter, "its time crosses workout {}", crossed.as_str())
            }
            Refusal::WorkoutHeld(workout) => {
                write!(
                    formatter,
                    "the account has already used workout id {}",
                    workout.as_str()
                )
            }
            Refusal::WorkoutIdTaken(workout) => {
                write!(
                    formatter,
                    "workout id {} is another account's",
                    workout.as_str()
                )
            }
            Refusal::FinishBeforeStart {
                started_at,
                finished_at,
            } => write!(
                formatter,
                "the workout would finish at {}, before it started at {}",
                finished_at.millis(),
                started_at.millis()
            ),
            Refusal::FinishAhead { finished_at, now } => write!(
                formatter,
                "the workout would finish at {}, and it is {} now",
                finished_at.millis(),
                now.millis()
            ),
            Refusal::FinishUndated {
                started_at,
                landing,
            } => write!(
                formatter,
                "the finish would land at {} on a workout started at {}",
                landing.millis(),
                started_at.millis()
            ),

            Refusal::PlanUnguarded(workout) => write!(
                formatter,
                "a device revises the plan of workout {} only under a guard on it",
                workout.as_str()
            ),
            Refusal::PlanAbsent(workout) => write!(
                formatter,
                "workout {} has no plan to revise, or would be left without one",
                workout.as_str()
            ),
            Refusal::PlanRenamed(workout) => write!(
                formatter,
                "the plan of workout {} keeps the routine name it has",
                workout.as_str()
            ),
            Refusal::PlanRepeats(movement) => write!(
                formatter,
                "the plan would name movement {} once more than it did",
                movement.as_str()
            ),
            Refusal::PlanLogged(movement) => write!(
                formatter,
                "movement {} has a logged set, so its lines stand",
                movement.as_str()
            ),

            Refusal::SetRedated(set) => {
                write!(
                    formatter,
                    "the instant of set {} is changed by a correction",
                    set.as_str()
                )
            }
            Refusal::SetOutsideWorkout {
                set,
                completed_at,
                started_at,
                finished_at,
            } => write!(
                formatter,
                "set {} was done at {}, outside the workout's {} to {}",
                set.as_str(),
                completed_at.millis(),
                started_at.millis(),
                finished_at.millis()
            ),
            Refusal::SetNamedTwice(set) => {
                write!(formatter, "set {} is named twice", set.as_str())
            }
            Refusal::SetNumberTwice { movement, number } => write!(
                formatter,
                "two sets of movement {} would be number {}",
                movement.as_str(),
                number.count()
            ),
            Refusal::SetMovementChanged { set, held, named } => write!(
                formatter,
                "set {} is of movement {}, not {}",
                set.as_str(),
                held.as_str(),
                named.as_str()
            ),
            Refusal::CorrectionEmpty(workout) => {
                write!(
                    formatter,
                    "the correction of workout {} names no set",
                    workout.as_str()
                )
            }

            Refusal::ProposalSourceForeign => {
                write!(
                    formatter,
                    "a device proposes for its own Coach, naming no connection or agent"
                )
            }
            Refusal::ProposalUnguarded(record) => {
                write!(
                    formatter,
                    "a device proposes a change to {record} only under a guard on it"
                )
            }
            Refusal::ProposalLines { count, bounds } => write!(
                formatter,
                "the proposed document holds {} to {} lines, and {count} is not",
                bounds.start(),
                bounds.end()
            ),
            Refusal::ProposalDiffers => {
                write!(
                    formatter,
                    "the proposed changes are not the ones its document makes"
                )
            }
            Refusal::ProposalSettled { state } => {
                write!(formatter, "the proposal is already {state}")
            }
            Refusal::ProposalSuperseded(reason) => {
                write!(formatter, "the proposal is out of date: {}", reason.name())
            }

            Refusal::LifterRegister(register) => {
                write!(formatter, "a lifter's message carries no {register}")
            }
            Refusal::QuestionLength { bytes } => write!(
                formatter,
                "a lifter's message holds up to {} bytes, and this one is {bytes}",
                Message::MAX_QUESTION_BYTES
            ),
            Refusal::AnswerUnsigned(message) => {
                write!(
                    formatter,
                    "answer {} names no device that writes it",
                    message.as_str()
                )
            }
            Refusal::MessageShape(error) => error.fmt(formatter),
            Refusal::MessageFinal { state, register } => write!(
                formatter,
                "the turn is {}, so its {register} stands",
                state.name()
            ),

            Refusal::WeighInAhead { day, latest } => write!(
                formatter,
                "a weigh-in is dated up to {}, and {} is after it",
                latest.text(),
                day.text()
            ),

            Refusal::IdTaken(named) => {
                write!(
                    formatter,
                    "{named} is there already and is not the one sent"
                )
            }
            Refusal::EditRepeatDiffers(movement) => write!(
                formatter,
                "the request id was used for another edit than this one of movement {}",
                movement.as_str()
            ),
            Refusal::ClockAhead { at, now } => write!(
                formatter,
                "{} is {} ms after now, which is {}",
                at.millis(),
                at.since(*now).as_millis(),
                now.millis()
            ),
            Refusal::NotesFull { count } => write!(
                formatter,
                "Coach keeps {} notes at most, and there are {count}",
                Note::MOST
            ),
            Refusal::SetBeforeWorkout {
                completed_at,
                started_at,
            } => write!(
                formatter,
                "{} is before the workout began, at {}",
                completed_at.millis(),
                started_at.millis()
            ),
            Refusal::ProposalChangesNothing(routine) => write!(
                formatter,
                "routine {} reads as the proposal would leave it",
                routine.as_str()
            ),
            Refusal::ProposalRemovesDiffer { unnamed, kept } => {
                let listed = |movements: &[MovementId]| {
                    let names: Vec<&str> = movements.iter().map(MovementId::as_str).collect();
                    names.join(", ")
                };
                let left_out = (!unnamed.is_empty()).then(|| {
                    format!(
                        "leaves out {}, which it does not name as removed",
                        listed(unnamed)
                    )
                });
                let named = (!kept.is_empty()).then(|| {
                    format!(
                        "names as removed {}, which it does not take out",
                        listed(kept)
                    )
                });
                let differences: Vec<String> = left_out.into_iter().chain(named).collect();
                write!(formatter, "the proposal {}", differences.join(", and "))
            }
            Refusal::SetRefused { set, because } => {
                write!(formatter, "set {}: {because}", set.as_str())
            }
            Refusal::LogShareOver(share) => write!(
                formatter,
                "log link {} is over, and its id opens no other",
                share.as_str()
            ),
        }
    }
}

impl Error for Refusal {}

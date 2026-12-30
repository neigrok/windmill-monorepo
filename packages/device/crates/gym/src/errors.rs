use std::fmt;

use product_gym::errors::{RecordRef, ValueError};
use product_gym::ids::{MovementId, WorkoutId};
use product_gym::plan_edit::PlanEditRefusal;
use product_gym::proposal::{Outdated, Verdict};
use sync_replica::errors::FrameFault;
use sync_replica_sqlite::errors::TurnError;

// A stored record that this build cannot read, by its type and its field: it never holds what was stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unreadable {
    record: &'static str,
    field: &'static str,
}

impl Unreadable {
    pub fn new(record: &'static str, field: &'static str) -> Unreadable {
        Unreadable { record, field }
    }
}

impl fmt::Display for Unreadable {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}.{}", self.record, self.field)
    }
}

// Why a read has no answer.
#[derive(Clone, Debug, PartialEq)]
pub enum ReadError {
    Turn(TurnError),
    Unreadable(Unreadable),
}

impl ReadError {
    // A turn that failed ends the call. A record nobody can read is an answer.
    pub fn answered<A>(read: Result<A, ReadError>) -> Result<Result<A, Unreadable>, TurnError> {
        match read {
            Ok(answer) => Ok(Ok(answer)),
            Err(ReadError::Unreadable(unreadable)) => Ok(Err(unreadable)),
            Err(ReadError::Turn(error)) => Err(error),
        }
    }
}

impl From<TurnError> for ReadError {
    fn from(error: TurnError) -> Self {
        ReadError::Turn(error)
    }
}

impl From<FrameFault> for ReadError {
    fn from(fault: FrameFault) -> Self {
        ReadError::Turn(TurnError::from(fault))
    }
}

impl From<Unreadable> for ReadError {
    fn from(unreadable: Unreadable) -> Self {
        ReadError::Unreadable(unreadable)
    }
}

// Where in a routine a target stands, both counted from none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TargetPlace {
    pub line: usize,
    pub set: usize,
}

// Why an act is not done: the rule it would break, or what became of the record it was made over.
#[derive(Clone, Debug, PartialEq)]
pub enum Refused {
    Name(ValueError),
    LineCount,
    SetCount { line: usize },
    LoadBound(TargetPlace),
    // Below zero on a movement that nothing assists.
    LoadFloor(TargetPlace),
    // The routines are not the ones that were put in order.
    OtherRoutines,
    // The one a person is in, which they end before they begin another.
    WorkoutOpen(WorkoutId),
    WorkoutFinished(WorkoutId),
    // The phone's clock says no time a workout can begin or end at.
    WorkoutUndated,
    UnknownMovement(MovementId),
    SetReps,
    SetNote,
    SetLoadBound,
    // Below zero on a movement that nothing assists.
    SetLoadFloor,
    SetNumberSpent,
    // Another set of the movement waits to be logged than the one that was named.
    OtherSet(MovementId),
    // Lighter or heavier than a person can be.
    BodyWeight,
    // Of a day that has not come yet where the person is.
    WeighInAhead,
    // The workout follows no plan.
    PlanAbsent,
    PlanEdit(PlanEditRefusal),
    NotInWorkout(MovementId),
    // Blank, or past what a note's title or its text may hold.
    NoteTitle,
    NoteBody,
    // As many notes as Coach reads are there already.
    NotesFull,
    // The person said the other thing to it before.
    ProposalSettled(Verdict),
    // What it would change was changed since, and nothing of it is applied.
    ProposalOutdated(Outdated),
    Gone(RecordRef),
    Taken(RecordRef),
    // What the act changes was changed since by another.
    Stale(RecordRef),
}

// Why an act drafted nothing.
#[derive(Clone, Debug, PartialEq)]
pub enum DraftError {
    Read(ReadError),
    Refused(Refused),
}

impl From<ReadError> for DraftError {
    fn from(error: ReadError) -> Self {
        DraftError::Read(error)
    }
}

impl From<TurnError> for DraftError {
    fn from(error: TurnError) -> Self {
        DraftError::Read(ReadError::Turn(error))
    }
}

impl From<Unreadable> for DraftError {
    fn from(unreadable: Unreadable) -> Self {
        DraftError::Read(ReadError::Unreadable(unreadable))
    }
}

impl From<Refused> for DraftError {
    fn from(refused: Refused) -> Self {
        DraftError::Refused(refused)
    }
}

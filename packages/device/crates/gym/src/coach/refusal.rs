use device_coach::call::AbilityRefusal;
use product_gym::coach::CallOutcome;
use product_gym::errors::Refusal;

use crate::coach::link_call::LinkCall;
use crate::errors::Unreadable;

// Why a call of Coach's is refused. The message keeps it by its outcome, and the model reads its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CoachRefusal {
    // Nothing this phone runs for Coach goes by that name.
    NotOffered,
    SeatRequired,
    // Not what the ability's schema takes.
    InvalidInput,
    // Past a bound that no schema states.
    InvalidArguments,
    LoadFloor,
    LoadBound,
    // A proposal that takes out other movements than the call names.
    RemovesDiffer,
    // Any other rule of the gym's, which the model is not told apart.
    Refused,
    ResultTooLarge,
}

impl CoachRefusal {
    pub fn outcome(self) -> CallOutcome {
        match self {
            CoachRefusal::NotOffered => CallOutcome::NotOffered,
            CoachRefusal::SeatRequired => CallOutcome::SeatRequired,
            CoachRefusal::InvalidInput => CallOutcome::InvalidInput,
            CoachRefusal::InvalidArguments => CallOutcome::InvalidArguments,
            CoachRefusal::LoadFloor => CallOutcome::LoadFloor,
            CoachRefusal::LoadBound => CallOutcome::LoadBound,
            CoachRefusal::RemovesDiffer => CallOutcome::RemovesDiffer,
            CoachRefusal::Refused => CallOutcome::Refused,
            CoachRefusal::ResultTooLarge => CallOutcome::ResultTooLarge,
        }
    }
}

impl From<CoachRefusal> for AbilityRefusal {
    fn from(refusal: CoachRefusal) -> AbilityRefusal {
        AbilityRefusal::new(refusal.outcome().name())
    }
}

impl From<&Refusal> for CoachRefusal {
    fn from(refusal: &Refusal) -> CoachRefusal {
        match refusal {
            Refusal::LoadFloor(_) => CoachRefusal::LoadFloor,
            Refusal::LoadBound(_) => CoachRefusal::LoadBound,
            Refusal::ProposalRemovesDiffer { .. } => CoachRefusal::RemovesDiffer,
            Refusal::SetRefused { because, .. } => CoachRefusal::from(&**because),
            Refusal::ServerField(_)
            | Refusal::MissingRegister { .. }
            | Refusal::BlankName(_)
            | Refusal::UnknownRecord(_)
            | Refusal::RecordDead(_)
            | Refusal::UnknownMovement(_)
            | Refusal::RoutineEmpty(_)
            | Refusal::SchemeEmpty(_)
            | Refusal::RoutineUncounted(_)
            | Refusal::RevisionSpent(_)
            | Refusal::CreationKept(_)
            | Refusal::MovementEnded(_)
            | Refusal::OverrideOfNothing(_)
            | Refusal::OverrideNamesOwn(_)
            | Refusal::WorkoutSent(_)
            | Refusal::WorkoutFinished(_)
            | Refusal::WorkoutOpen(_)
            | Refusal::WorkoutOverlap { .. }
            | Refusal::WorkoutHeld(_)
            | Refusal::WorkoutIdTaken(_)
            | Refusal::FinishBeforeStart { .. }
            | Refusal::FinishAhead { .. }
            | Refusal::FinishUndated { .. }
            | Refusal::PlanUnguarded(_)
            | Refusal::PlanAbsent(_)
            | Refusal::PlanRenamed(_)
            | Refusal::PlanRepeats(_)
            | Refusal::PlanLogged(_)
            | Refusal::SetRedated(_)
            | Refusal::SetNumberSpent(_)
            | Refusal::SetOutsideWorkout { .. }
            | Refusal::SetBeforeWorkout { .. }
            | Refusal::SetNamedTwice(_)
            | Refusal::SetNumberTwice { .. }
            | Refusal::SetMovementChanged { .. }
            | Refusal::CorrectionEmpty(_)
            | Refusal::ProposalSourceForeign
            | Refusal::ProposalUnguarded(_)
            | Refusal::ProposalLines { .. }
            | Refusal::ProposalDiffers
            | Refusal::ProposalSettled { .. }
            | Refusal::ProposalSuperseded(_)
            | Refusal::LifterRegister(_)
            | Refusal::QuestionLength { .. }
            | Refusal::AnswerUnsigned(_)
            | Refusal::MessageShape(_)
            | Refusal::MessageFinal { .. }
            | Refusal::WeighInAhead { .. }
            | Refusal::IdTaken(_)
            | Refusal::EditRepeatDiffers(_)
            | Refusal::ClockAhead { .. }
            | Refusal::NotesFull { .. }
            | Refusal::ProposalChangesNothing(_)
            | Refusal::LogShareOver(_) => CoachRefusal::Refused,
        }
    }
}

// Why the phone has no result of a call: the model is told that it was refused, the service is asked in its place, and a record nobody can read ends the turn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unanswered {
    Refused(CoachRefusal),
    AsksService(LinkCall),
    Unreadable(Unreadable),
}

impl From<CoachRefusal> for Unanswered {
    fn from(refusal: CoachRefusal) -> Unanswered {
        Unanswered::Refused(refusal)
    }
}

impl From<LinkCall> for Unanswered {
    fn from(link: LinkCall) -> Unanswered {
        Unanswered::AsksService(link)
    }
}

impl From<Unreadable> for Unanswered {
    fn from(unreadable: Unreadable) -> Unanswered {
        Unanswered::Unreadable(unreadable)
    }
}

impl From<Refusal> for Unanswered {
    fn from(refusal: Refusal) -> Unanswered {
        Unanswered::Refused(CoachRefusal::from(&refusal))
    }
}

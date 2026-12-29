use std::slice;

use device_kit::acts::Undrafted;
use device_kit::day::LocalDay;
use device_kit::draft::Draft;
use product_gym::ids::{NoteId, RoutineId, WorkoutId};
use product_gym::movement::Seeds;
use product_gym::proposal::Verdict;
use product_gym::values::RestSeconds;
use sync_core::id::RecordId;
use sync_replica::model::notice::ReadNotice;
use sync_replica::queries::arguments::ScopeType;
use sync_replica::views::view::ViewKind;
use sync_replica_sqlite::errors::TurnError;
use sync_replica_sqlite::function::{Drafted, WritingDesk, WritingFunction};

use crate::errors::{DraftError, ReadError, Refused, Unreadable};
use crate::history::weigh_ins::{WeighInSave, WeighIns};
use crate::movement_edit::{HeldMovements, MovementEdit, NewMovement};
use crate::not_taken::acts::NotTakenAct;
use crate::notes::{HeldNotes, NoteSave, Notes};
use crate::proposals::decision::{Decision, ProposalName};
use crate::proposals::held::HeldProposals;
use crate::records::GymScope;
use crate::rest::RestPreference;
use crate::routine_save::{HeldRoutines, RoutineSave};
use crate::routines::Routines;
use crate::workout::acts::WorkoutAct;

// What a person did in their gym.
#[derive(Clone, Debug, PartialEq)]
pub enum GymAct {
    AddMovement(NewMovement),
    EditMovement(MovementEdit),
    SaveRoutine(RoutineSave),
    // Every routine that is shown, in the order they now stand.
    ReorderRoutines(Vec<RoutineId>),
    DeleteRoutine(RoutineId),
    // After a routine, or with nothing planned. One workout is open at a time.
    StartWorkout(Option<RoutineId>),
    InWorkout(WorkoutId, WorkoutAct),
    // To a workout that the account has not taken.
    ToNotTaken(WorkoutId, NotTakenAct),
    // The next of the finished workouts that were refused only for another one that was open.
    SendNotTaken,
    SaveWeighIn(WeighInSave),
    DeleteWeighIn(LocalDay),
    SaveNote(NoteSave),
    // Below another note, or to the top.
    MoveNote(NoteId, Option<NoteId>),
    DeleteNote(NoteId),
    // Only a person decides on what Coach proposes.
    DecideProposal(ProposalName, Verdict),
    // How long to rest where a movement has no rest of its own, none for not at all.
    SetRest(Option<RestSeconds>),
    // What the account did not take has been read, and is told no more.
    CloseRefused(ReadNotice),
}

impl GymAct {
    // What the act writes over what the store holds of it, none where it changes nothing.
    fn draft(
        &self,
        desk: &mut WritingDesk<'_, '_>,
        seeds: &Seeds,
    ) -> Result<Option<Draft>, DraftError> {
        match self {
            GymAct::AddMovement(movement) => Ok(Some(movement.drafted(Draft::new()))),
            GymAct::EditMovement(edit) => {
                let movements = HeldMovements::read(desk.store(), seeds)?;
                Ok(movements.draft(edit)?)
            }
            GymAct::SaveRoutine(save) => {
                let routines = HeldRoutines::read(desk.store())?;
                let movements = HeldMovements::read(desk.store(), seeds)?;
                Ok(save.draft(&routines, &movements)?)
            }
            GymAct::ReorderRoutines(order) => {
                let routines = Routines::read(desk.store(), ViewKind::Drawn)?;
                Ok(routines.reorder(order)?)
            }
            GymAct::DeleteRoutine(id) => {
                let routines = Routines::read(desk.store(), ViewKind::Drawn)?;
                Ok(routines.deletion(id))
            }
            GymAct::StartWorkout(routine) => Ok(Some(WorkoutAct::start(routine.as_ref(), desk)?)),
            GymAct::InWorkout(workout, act) => act.draft(workout, desk, seeds),
            GymAct::ToNotTaken(workout, act) => act.draft(workout, desk, seeds),
            GymAct::SendNotTaken => NotTakenAct::sent_by_itself(desk, seeds),
            GymAct::SaveWeighIn(save) => Ok(Some(save.draft(WorkoutAct::now(desk)))),
            GymAct::DeleteWeighIn(day) => Ok(WeighIns::read(desk.store())?.deletion(*day)),
            GymAct::SaveNote(save) => {
                let notes = HeldNotes::read(desk.store())?;
                Ok(save.draft(&notes)?)
            }
            GymAct::MoveNote(id, below) => {
                let notes = HeldNotes::read(desk.store())?;
                Ok(notes.placing(id, below.as_ref())?)
            }
            GymAct::DeleteNote(id) => {
                let notes = Notes::read(desk.store(), ViewKind::Drawn)?;
                Ok(notes.deletion(id))
            }
            GymAct::DecideProposal(proposal, verdict) => {
                let now = WorkoutAct::now(desk);
                let decision = Decision::new(proposal.clone(), *verdict, now);
                let proposals = HeldProposals::read(desk.store(), seeds, now)?;
                proposals.draft(&decision)
            }
            GymAct::SetRest(rest) => {
                let held = RestPreference::read(desk.store())?;
                Ok(RestPreference::new(*rest, held.has_sound()).draft(&held))
            }
            GymAct::CloseRefused(read) => Ok(Some(Draft::new().letting_go(slice::from_ref(read)))),
        }
    }
}

// An act over the store, with the movements every account has.
#[derive(Clone)]
pub struct RunAct<'s> {
    act: GymAct,
    seeds: &'s Seeds,
}

impl<'s> RunAct<'s> {
    pub fn new(act: GymAct, seeds: &'s Seeds) -> RunAct<'s> {
        RunAct { act, seeds }
    }
}

impl WritingFunction for RunAct<'_> {
    type Answer = Result<(), Undrafted<Refused, Unreadable>>;

    fn run(self, desk: &mut WritingDesk<'_, '_>) -> Result<Drafted<Self::Answer>, TurnError> {
        let draft = match self.act.draft(desk, self.seeds) {
            Ok(Some(draft)) => draft,
            Ok(None) => return Ok(Drafted::new(Ok(()), None)),
            Err(DraftError::Refused(refused)) => {
                return Ok(Drafted::new(Err(Undrafted::Refused(refused)), None));
            }
            Err(DraftError::Read(ReadError::Unreadable(unreadable))) => {
                return Ok(Drafted::new(Err(Undrafted::Unreadable(unreadable)), None));
            }
            Err(DraftError::Read(ReadError::Turn(error))) => return Err(error),
        };

        let gym = GymScope::new()?;
        let gesture = draft.gesture(desk.store().registry(), gym.scope())?;
        Ok(Drafted::new(Ok(()), Some(gesture)))
    }
}

// An id for a routine or a movement that an editor makes before it is saved: the lines of the one name the other.
#[derive(Clone)]
pub struct MintId {
    type_name: &'static str,
}

impl MintId {
    pub fn new(type_name: &'static str) -> MintId {
        MintId { type_name }
    }
}

impl WritingFunction for MintId {
    type Answer = RecordId;

    fn run(self, desk: &mut WritingDesk<'_, '_>) -> Result<Drafted<RecordId>, TurnError> {
        let gym = GymScope::new()?;
        let of_type = ScopeType::new(desk.store().registry(), gym.scope().clone(), self.type_name)?;
        let id = desk.mint_record_id(of_type)?;

        Ok(Drafted::new(id, None))
    }
}

use device_kit::draft::Draft;
use device_kit::watch::{Watch, Written};
use product_gym::ids::RoutineId;
use product_gym::movement::Seeds;
use sync_core::id::RecordId;
use sync_replica::outcome::{CommitAnswer, DecidedAnswer, LocalRefusal};
use sync_replica::queries::arguments::ScopeType;
use sync_replica::views::view::ViewKind;
use sync_replica_sqlite::errors::TurnError;
use sync_replica_sqlite::function::{Drafted, LentStore, WritingDesk, WritingFunction};

use crate::errors::{DraftError, ReadError, Refused, Unreadable};
use crate::movement_edit::{HeldMovements, MovementEdit, NewMovement};
use crate::records::GymScope;
use crate::routine_save::{HeldRoutines, RoutineSave};
use crate::routines::Routines;

// Why nothing was drafted.
#[derive(Clone, Debug, PartialEq)]
pub enum Undrafted {
    Refused(Refused),
    // What the store holds of what the act is over is nothing this build knows.
    Unreadable(Unreadable),
}

#[derive(Clone, Debug, PartialEq)]
pub enum GymOutcome {
    // It stands in the store, or stood there already.
    Done,
    Refused(Refused),
    // The phone's own replica took it for more than it may send.
    NotTaken(LocalRefusal),
    Unreadable(Unreadable),
}

// An act that the store has answered.
#[derive(Debug)]
pub struct Acted(Written<Result<(), Undrafted>>);

impl Acted {
    pub fn new(written: Written<Result<(), Undrafted>>) -> Acted {
        Acted(written)
    }

    pub fn outcome(&self) -> GymOutcome {
        match self.0.answer() {
            Err(Undrafted::Refused(refused)) => return GymOutcome::Refused(refused.clone()),
            Err(Undrafted::Unreadable(unreadable)) => return GymOutcome::Unreadable(*unreadable),
            Ok(()) => {}
        }

        let answer = self.0.decided().and_then(|decided| decided.answer());
        if let Some(DecidedAnswer::Commit(CommitAnswer::Refused(refusal))) = answer {
            return GymOutcome::NotTaken(refusal.clone());
        }

        GymOutcome::Done
    }

    // Whether an answer shown before is to be asked again.
    pub fn outdates(&self, watch: &Watch) -> bool {
        self.0.outdates(watch)
    }
}

// What a person did to their routines and movements.
#[derive(Clone, Debug, PartialEq)]
pub enum GymAct {
    AddMovement(NewMovement),
    EditMovement(MovementEdit),
    SaveRoutine(RoutineSave),
    // Every routine that is shown, in the order they now stand.
    ReorderRoutines(Vec<RoutineId>),
    DeleteRoutine(RoutineId),
}

impl GymAct {
    // What the act writes over what the store holds of it, none where it changes nothing.
    fn draft(
        &self,
        store: &mut LentStore<'_, '_>,
        seeds: &Seeds,
    ) -> Result<Option<Draft>, DraftError> {
        match self {
            GymAct::AddMovement(movement) => Ok(Some(movement.drafted(Draft::new()))),
            GymAct::EditMovement(edit) => {
                let movements = HeldMovements::read(store, seeds)?;
                Ok(movements.draft(edit)?)
            }
            GymAct::SaveRoutine(save) => {
                let routines = HeldRoutines::read(store)?;
                let movements = HeldMovements::read(store, seeds)?;
                Ok(save.draft(&routines, &movements)?)
            }
            GymAct::ReorderRoutines(order) => {
                let routines = Routines::read(store, ViewKind::Drawn)?;
                Ok(routines.reorder(order)?)
            }
            GymAct::DeleteRoutine(id) => {
                let routines = Routines::read(store, ViewKind::Drawn)?;
                Ok(routines.deletion(id))
            }
        }
    }
}

// An act over the store, with the movements every account has.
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
    type Answer = Result<(), Undrafted>;

    fn run(self, desk: &mut WritingDesk<'_, '_>) -> Result<Drafted<Self::Answer>, TurnError> {
        let draft = match self.act.draft(desk.store(), self.seeds) {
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

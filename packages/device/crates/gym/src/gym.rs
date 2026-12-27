use device_kit::errors::StoreError;
use device_kit::store::{DataPlace, ProductStore};
use device_kit::watch::Observed;
use product_gym::ids::{MovementId, RoutineId};
use product_gym::movement::Seeds;
use sync_replica::instance::presence::Presence;
use sync_replica_sqlite::function::WritePlan;

use crate::acts::{Acted, GymAct, MintId, RunAct};
use crate::catalogue::{Catalogue, ReadCatalogue};
use crate::errors::Unreadable;
use crate::records::GymScope;
use crate::routines::{Program, ReadProgram};
use crate::seeds::SeedList;

// The gym of a phone: its routines and movements, over a store of their own.
pub struct Gym {
    store: ProductStore,
    seeds: Seeds,
}

impl Gym {
    const REGISTRY: &'static str =
        include_str!("../../../../api-contract/gym/sync/gym.registry.json");

    pub fn new(place: &DataPlace, presence: Presence) -> Result<Gym, StoreError> {
        let store = ProductStore::new(place, "gym", Gym::REGISTRY, presence)?;

        Ok(Gym {
            store,
            seeds: SeedList::seeds(),
        })
    }

    pub fn store(&self) -> &ProductStore {
        &self.store
    }

    pub fn program(&self) -> Result<Observed<Result<Program, Unreadable>>, StoreError> {
        self.store.read(ReadProgram::new(&self.seeds))
    }

    pub fn catalogue(&self) -> Result<Observed<Result<Catalogue, Unreadable>>, StoreError> {
        self.store.read(ReadCatalogue::new(&self.seeds))
    }

    pub fn act(&self, plan: WritePlan, act: GymAct) -> Result<Acted, StoreError> {
        let written = self.store.write(plan, RunAct::new(act, &self.seeds))?;

        Ok(Acted::new(written))
    }

    pub fn mint_routine_id(&self, plan: WritePlan) -> Result<RoutineId, StoreError> {
        let minted = self.mint(plan, GymScope::ROUTINE)?;
        let Ok(id) = RoutineId::new(&minted) else {
            unreachable!("the registry mints a routine's id by the pattern the id is held to");
        };

        Ok(id)
    }

    pub fn mint_movement_id(&self, plan: WritePlan) -> Result<MovementId, StoreError> {
        let minted = self.mint(plan, GymScope::OWN_MOVEMENT)?;
        let Ok(id) = MovementId::new(&minted) else {
            unreachable!("the registry mints a movement's id by the pattern the id is held to");
        };

        Ok(id)
    }

    fn mint(&self, plan: WritePlan, type_name: &'static str) -> Result<Box<str>, StoreError> {
        let minted = self.store.write(plan, MintId::new(type_name))?;

        Ok(minted.answer().text().unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::{env, fs, process};

    use product_gym::errors::RecordRef;
    use product_gym::movement::{Equipment, LoadCount, Loading, Pattern};
    use product_gym::plan::{PlanEntry, SetTarget, Targets};
    use product_gym::routine::Routine;
    use product_gym::values::{HeldLoad, Name, TargetReps};
    use sync_replica::clock::ClockReading;
    use sync_replica::model::replica_meta::Binding;
    use sync_replica::queries::binding::BindingQuery;
    use sync_replica_sqlite::errors::TurnError;
    use sync_replica_sqlite::function::{LentStore, ReadingFunction};

    use super::*;
    use crate::acts::GymOutcome;
    use crate::errors::Refused;
    use crate::movement_edit::{MovementEdit, NewMovement};
    use crate::routine_save::{RoutineSave, StagedMovement};

    struct Phone {
        root: PathBuf,
        gym: Gym,
    }

    impl Phone {
        fn new(test: &str) -> Phone {
            let root = env::temp_dir().join(format!("gym_{test}_{}", process::id()));
            fs::create_dir_all(&root).unwrap();
            let gym = Phone::open(&root);

            Phone { root, gym }
        }

        fn open(root: &Path) -> Gym {
            Gym::new(&DataPlace::new(root, root), Presence::new(true)).unwrap()
        }

        fn plan(&self) -> WritePlan {
            let planned = self.gym.store().read(AskBinding).unwrap().into_parts().0;
            WritePlan::new(planned, ClockReading::new(5000, 1000, "first boot"))
        }

        fn act(&self, act: GymAct) -> GymOutcome {
            self.gym.act(self.plan(), act).unwrap().outcome()
        }

        fn add_routine(&self, name: &str, position: u32) -> Routine {
            let id = self.gym.mint_routine_id(self.plan()).unwrap();
            let routine =
                Routine::new(id, Name::new(name), vec![line("back-squat")]).with_position(position);
            let save = RoutineSave::new(None, routine.clone(), vec![]);
            assert_eq!(self.act(GymAct::SaveRoutine(save)), GymOutcome::Done);
            routine
        }

        fn program(&self) -> Program {
            self.gym.program().unwrap().into_parts().0.unwrap()
        }

        fn routine_names(&self) -> Vec<String> {
            let program = self.program();
            let routines = program.routines().all().iter();
            routines.map(|routine| routine.name().as_str().to_owned()).collect()
        }

        fn found(&self, words: &str) -> Vec<String> {
            let program = self.program();
            let found = program.catalogue().search(words).into_iter();
            found.map(|movement| movement.name().as_str().to_owned()).collect()
        }
    }

    impl Drop for Phone {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    struct AskBinding;

    impl ReadingFunction for AskBinding {
        type Answer = Option<Binding>;

        fn run(self, store: &mut LentStore<'_, '_>) -> Result<Self::Answer, TurnError> {
            store.read(&BindingQuery)
        }
    }

    fn line(movement: &str) -> PlanEntry {
        let target = SetTarget::new(
            Some(TargetReps::new(5).unwrap()),
            Some(HeldLoad::new(80.0).unwrap()),
        );
        let movement = MovementId::new(movement).unwrap();
        PlanEntry::new(movement, Targets::new(Some(vec![target]), None))
    }

    #[test]
    fn a_routine_and_the_movements_made_for_it_are_there_when_the_gym_is_opened_again() {
        let mut phone = Phone::new("opened_again");
        let program = phone.program();
        let squat = program.catalogue().find(&MovementId::new("back-squat").unwrap()).unwrap();

        let press_id = phone.gym.mint_movement_id(phone.plan()).unwrap();
        let single = Loading::new(Equipment::Dumbbell, 1).unwrap();
        let press =
            NewMovement::new(press_id.clone(), "Big press", Pattern::Press, single, None).unwrap();
        let renamed = MovementEdit::new(squat.clone(), "Big squat", squat.loading());

        let routine_id = phone.gym.mint_routine_id(phone.plan()).unwrap();
        let lines = vec![line("back-squat"), line(press_id.as_str())];
        let routine = Routine::new(routine_id, Name::new("Big day"), lines);
        let staged = vec![StagedMovement::New(press), StagedMovement::Edited(renamed)];
        let save = RoutineSave::new(None, routine.clone(), staged);
        assert_eq!(phone.act(GymAct::SaveRoutine(save)), GymOutcome::Done);

        phone.gym = Phone::open(&phone.root);
        let program = phone.program();
        let press = program.catalogue().find(&press_id).unwrap();
        assert_eq!(program.routines().all(), [routine]);
        assert_eq!(press.name().as_str(), "Big press");
        assert_eq!(press.dumbbells(), Some(LoadCount::One));
        assert_eq!(phone.found("big"), ["Big press", "Big squat"]);
        assert_eq!(phone.found("back squat"), ["Big squat"]);
    }

    #[test]
    fn a_deleted_routine_is_gone_and_deleting_it_again_writes_nothing() {
        let phone = Phone::new("deleted");
        let small = phone.add_routine("Small day", 0);
        let big = phone.add_routine("Big day", 1);
        let other = phone.add_routine("Other day", 2);

        let delete = GymAct::DeleteRoutine(small.id().clone());
        assert_eq!(phone.act(delete.clone()), GymOutcome::Done);
        assert_eq!(phone.routine_names(), ["Big day", "Other day"]);

        let shown = phone.gym.program().unwrap();
        let again = phone.gym.act(phone.plan(), delete).unwrap();
        assert_eq!(again.outcome(), GymOutcome::Done);
        assert!(!again.outdates(shown.watch()));

        // It can still be undone, and the ones that are shown can be put in order meanwhile.
        let order = vec![other.id().clone(), big.id().clone()];
        assert_eq!(phone.act(GymAct::ReorderRoutines(order)), GymOutcome::Done);
        assert_eq!(phone.routine_names(), ["Other day", "Big day"]);

        let gone = small.clone().with_name(Name::new("Another name"));
        let save = RoutineSave::new(Some(small.clone()), gone, vec![]);
        let refused = Refused::Gone(RecordRef::Routine(small.id().clone()));
        assert_eq!(
            phone.act(GymAct::SaveRoutine(save)),
            GymOutcome::Refused(refused)
        );
    }

    #[test]
    fn an_act_outdates_only_what_shows_what_it_changed() {
        let phone = Phone::new("outdated");
        let program = phone.gym.program().unwrap();
        let catalogue = phone.gym.catalogue().unwrap();

        let id = phone.gym.mint_routine_id(phone.plan()).unwrap();
        let routine = Routine::new(id, Name::new("Big day"), vec![line("back-squat")]);
        let save = GymAct::SaveRoutine(RoutineSave::new(None, routine, vec![]));
        let saved = phone.gym.act(phone.plan(), save).unwrap();
        assert!(saved.outdates(program.watch()));
        assert!(!saved.outdates(catalogue.watch()));

        let id = phone.gym.mint_movement_id(phone.plan()).unwrap();
        let bar = Loading::new(Equipment::Barbell, 1).unwrap();
        let press = NewMovement::new(id, "Big press", Pattern::Press, bar, None).unwrap();
        let added = phone.gym.act(phone.plan(), GymAct::AddMovement(press)).unwrap();
        assert!(added.outdates(catalogue.watch()));
    }
}

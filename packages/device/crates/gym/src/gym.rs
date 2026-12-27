use device_kit::acts::{Acted, Held};
use device_kit::errors::StoreError;
use device_kit::store::{DataPlace, ProductStore};
use device_kit::watch::Observed;
use product_gym::ids::{MovementId, RoutineId, WorkoutId};
use product_gym::movement::Seeds;
use product_gym::time::EpochMillis;
use sync_replica::instance::presence::Presence;
use sync_replica_sqlite::function::WritePlan;

use crate::acts::{GymAct, MintId, RunAct};
use crate::catalogue::{Catalogue, ReadCatalogue};
use crate::errors::{Found, Refused, Unreadable};
use crate::records::GymScope;
use crate::routines::{Program, ReadProgram};
use crate::seeds::SeedList;
use crate::workout::open::{OpenWorkout, ReadOpenWorkout};
use crate::workout::receipt::{ReadReceipt, WorkoutReceipt};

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

    pub fn program(&self) -> Result<Observed<Result<Held<Program>, Unreadable>>, StoreError> {
        self.store.read(ReadProgram::new(&self.seeds))
    }

    pub fn catalogue(&self) -> Result<Observed<Result<Catalogue, Unreadable>>, StoreError> {
        self.store.read(ReadCatalogue::new(&self.seeds))
    }

    // The workout a person is in at a moment, if they are in one.
    pub fn open_workout(
        &self,
        now: EpochMillis,
    ) -> Result<Observed<Found<OpenWorkout>>, StoreError> {
        self.store.read(ReadOpenWorkout::new(&self.seeds, now))
    }

    // None where the workout is not over, or not there.
    pub fn receipt(
        &self,
        id: &WorkoutId,
        now: EpochMillis,
    ) -> Result<Observed<Found<WorkoutReceipt>>, StoreError> {
        self.store.read(ReadReceipt::new(&self.seeds, id.clone(), now))
    }

    pub fn act(
        &self,
        plan: WritePlan,
        act: GymAct,
    ) -> Result<Acted<Refused, Unreadable>, StoreError> {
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
    use std::time::Instant;
    use std::{env, fs, process};

    use device_kit::acts::{Outcome, Undrafted};
    use device_kit::draft::{Draft, RecordWrite};
    use product_gym::errors::RecordRef;
    use product_gym::movement::{Equipment, LoadCount, Loading, Pattern};
    use product_gym::plan::{PlanEntry, SetTarget, Targets};
    use product_gym::plan_edit::PlanEditRefusal;
    use product_gym::proposal::LineChange;
    use product_gym::reads::plan_changes::PlanOffer;
    use product_gym::routine::Routine;
    use product_gym::values::{HeldLoad, Name, RestSeconds, TargetReps};
    use product_gym::workout::Workout;
    use sync_core::id::RecordId;
    use sync_core::json::Json;
    use sync_core::number::Number;
    use sync_replica::clock::ClockReading;
    use sync_replica_sqlite::errors::TurnError;
    use sync_replica_sqlite::function::{Drafted, WritingDesk, WritingFunction};

    use super::*;
    use crate::movement_edit::{MovementEdit, NewMovement};
    use crate::routine_save::{RoutineSave, StagedMovement};
    use crate::workout::acts::WorkoutAct;
    use crate::workout::edit::WorkoutEdit;
    use crate::workout::sets::{NewSet, SetFix};

    struct Phone {
        root: PathBuf,
        gym: Gym,
        now: u64,
    }

    impl Phone {
        fn new(test: &str) -> Phone {
            let root = env::temp_dir().join(format!("gym_{test}_{}", process::id()));
            fs::create_dir_all(&root).unwrap();
            let gym = Phone::open(&root);

            Phone {
                root,
                gym,
                now: 5000,
            }
        }

        fn open(root: &Path) -> Gym {
            Gym::new(&DataPlace::new(root, root), Presence::new(true)).unwrap()
        }

        fn plan(&self) -> WritePlan {
            let planned = self.held().binding().cloned();
            WritePlan::new(planned, ClockReading::new(self.now, self.now, "first boot"))
        }

        fn act(&self, act: GymAct) -> Outcome<Refused, Unreadable> {
            self.gym.act(self.plan(), act).unwrap().outcome()
        }

        fn add_routine(&self, name: &str, position: u32) -> Routine {
            let id = self.gym.mint_routine_id(self.plan()).unwrap();
            let routine =
                Routine::new(id, Name::new(name), vec![line("back-squat")]).with_position(position);
            let save = RoutineSave::new(None, routine.clone(), vec![]);
            assert_eq!(self.act(GymAct::SaveRoutine(save)), Outcome::Done(()));
            routine
        }

        fn add_day(&self, name: &str, movements: &[&str]) -> Routine {
            let id = self.gym.mint_routine_id(self.plan()).unwrap();
            let lines = movements.iter().copied().map(line).collect();
            let routine = Routine::new(id, Name::new(name), lines);
            let save = RoutineSave::new(None, routine.clone(), vec![]);
            assert_eq!(self.act(GymAct::SaveRoutine(save)), Outcome::Done(()));
            routine
        }

        fn start(&self, routine: Option<&Routine>) -> WorkoutId {
            let start = GymAct::StartWorkout(routine.map(|routine| routine.id().clone()));
            assert_eq!(self.act(start), Outcome::Done(()));
            self.open_workout().unwrap().id().clone()
        }

        fn in_workout(&self, id: &WorkoutId, act: WorkoutAct) -> Outcome<Refused, Unreadable> {
            self.act(GymAct::InWorkout(id.clone(), act))
        }

        fn log_set(&self, id: &WorkoutId, movement: &str, kg: f64) -> Outcome<Refused, Unreadable> {
            let movement = MovementId::new(movement).unwrap();
            let load = HeldLoad::new(kg).unwrap();
            let set = NewSet::new(movement, load, 5).unwrap();
            self.in_workout(id, WorkoutAct::LogSet(set))
        }

        fn edit(&self, id: &WorkoutId, edit: WorkoutEdit) -> Outcome<Refused, Unreadable> {
            let seen = self.open_workout().unwrap().plan().cloned();
            self.in_workout(id, WorkoutAct::Edit { seen, edit })
        }

        fn open_workout(&self) -> Option<OpenWorkout> {
            let read = self.gym.open_workout(EpochMillis::new(self.now)).unwrap();
            match read.into_parts().0 {
                Found::Here(open) => Some(open.shown().clone()),
                Found::Nothing => None,
                Found::Unreadable(unreadable) => panic!("{unreadable:?}"),
            }
        }

        fn receipt(&self, id: &WorkoutId) -> Option<WorkoutReceipt> {
            let read = self.gym.receipt(id, EpochMillis::new(self.now)).unwrap();
            match read.into_parts().0 {
                Found::Here(receipt) => Some(receipt.shown().clone()),
                Found::Nothing => None,
                Found::Unreadable(unreadable) => panic!("{unreadable:?}"),
            }
        }

        fn held(&self) -> Held<Program> {
            self.gym.program().unwrap().into_parts().0.unwrap()
        }

        fn program(&self) -> Program {
            self.held().shown().clone()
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

    fn line(movement: &str) -> PlanEntry {
        let target = SetTarget::new(
            Some(TargetReps::new(5).unwrap()),
            Some(HeldLoad::new(80.0).unwrap()),
        );
        let movement = MovementId::new(movement).unwrap();
        PlanEntry::new(movement, Targets::new(Some(vec![target]), None))
    }

    fn movement(id: &str) -> MovementId {
        MovementId::new(id).unwrap()
    }

    fn walked(open: &OpenWorkout) -> Vec<(&str, usize)> {
        let movements = open.movements().iter();
        movements.map(|movement| (movement.id().as_str(), movement.sets().len())).collect()
    }

    fn selected(open: &OpenWorkout) -> &str {
        open.selected().unwrap().as_str()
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
        assert_eq!(phone.act(GymAct::SaveRoutine(save)), Outcome::Done(()));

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
        assert_eq!(phone.act(delete.clone()), Outcome::Done(()));
        assert_eq!(phone.routine_names(), ["Big day", "Other day"]);

        let shown = phone.gym.program().unwrap();
        let again = phone.gym.act(phone.plan(), delete).unwrap();
        assert_eq!(again.outcome(), Outcome::Done(()));
        assert!(!again.outdates(shown.watch()));

        // It can still be undone, and the ones that are shown can be put in order meanwhile.
        let order = vec![other.id().clone(), big.id().clone()];
        assert_eq!(phone.act(GymAct::ReorderRoutines(order)), Outcome::Done(()));
        assert_eq!(phone.routine_names(), ["Other day", "Big day"]);

        let gone = small.clone().with_name(Name::new("Another name"));
        let save = RoutineSave::new(Some(small.clone()), gone, vec![]);
        let refused = Refused::Gone(RecordRef::Routine(small.id().clone()));
        assert_eq!(
            phone.act(GymAct::SaveRoutine(save)),
            Outcome::Refused(refused)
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
    #[test]
    fn a_workout_killed_in_the_middle_is_found_again_whole() {
        let mut phone = Phone::new("killed");
        let routine = phone.add_day("Big day", &["back-squat", "bench-press"]);
        let id = phone.start(Some(&routine));

        phone.now += 60_000;
        assert_eq!(phone.log_set(&id, "back-squat", 80.0), Outcome::Done(()));
        assert_eq!(selected(&phone.open_workout().unwrap()), "bench-press");
        assert_eq!(
            phone.edit(&id, WorkoutEdit::Add(movement("deadlift"))),
            Outcome::Done(())
        );
        phone.now += 60_000;
        assert_eq!(phone.log_set(&id, "deadlift", 100.0), Outcome::Done(()));
        let before = phone.open_workout().unwrap();

        phone.gym = Phone::open(&phone.root);
        let open = phone.open_workout().unwrap();
        assert_eq!(open, before);
        assert_eq!(
            walked(&open),
            [("back-squat", 1), ("bench-press", 0), ("deadlift", 1)]
        );
        assert_eq!(selected(&open), "deadlift");
        assert_eq!(open.resting_since(), Some(EpochMillis::new(125_000)));

        // The routine stands as it was, and the workout says what became of its plan.
        assert_eq!(
            phone.program().routines().find(routine.id()),
            Some(&routine)
        );
        assert_eq!(phone.in_workout(&id, WorkoutAct::Finish), Outcome::Done(()));
        let receipt = phone.receipt(&id).unwrap();
        assert_eq!(receipt.routine_name(), Some("Big day"));
        assert_eq!(receipt.volume_kg(), Some(900.0));
        let changes = receipt.changes().unwrap();
        assert_eq!(
            (changes.change_count(), changes.offer()),
            (1, PlanOffer::Save)
        );

        // Kept, the plan is the routine's from now on, and there is nothing left to keep.
        assert_eq!(
            phone.in_workout(&id, WorkoutAct::KeepPlan),
            Outcome::Done(())
        );
        let program = phone.program();
        let kept = program.routines().find(routine.id()).unwrap().entries().iter();
        let kept: Vec<&str> = kept.map(|line| line.movement().as_str()).collect();
        assert_eq!(kept, ["back-squat", "bench-press", "deadlift"]);
        let receipt = phone.receipt(&id).unwrap();
        assert_eq!(receipt.changes().unwrap().offer(), PlanOffer::Nothing);
    }

    #[test]
    fn a_second_workout_starts_only_once_the_first_is_over_or_left_for_four_hours() {
        let mut phone = Phone::new("two_starts");
        let first = phone.start(None);
        assert_eq!(phone.log_set(&first, "back-squat", 80.0), Outcome::Done(()));

        let open = Outcome::Refused(Refused::WorkoutOpen(first.clone()));
        assert_eq!(phone.act(GymAct::StartWorkout(None)), open);

        // It closes itself at its last set, and what was left in it is where the next one starts from.
        phone.now += Workout::STALE_AFTER.as_millis() as u64;
        assert_eq!(phone.open_workout(), None);
        let closed = phone.receipt(&first).unwrap();
        assert_eq!(
            closed.workout().finish().unwrap().at(),
            EpochMillis::new(5000)
        );

        let second = phone.start(None);
        assert_ne!(second, first);
        assert_eq!(
            phone.edit(&second, WorkoutEdit::Add(movement("back-squat"))),
            Outcome::Done(())
        );
        let open = phone.open_workout().unwrap();
        assert_eq!(
            open.movements()[0].prefill().load(),
            HeldLoad::new(80.0).unwrap()
        );
    }

    #[test]
    fn a_set_whose_deletion_can_still_be_undone_keeps_its_workout_open() {
        let mut phone = Phone::new("undoable");
        let id = phone.start(None);
        phone.now += 3 * 3_600_000;
        assert_eq!(phone.log_set(&id, "back-squat", 80.0), Outcome::Done(()));
        let set = phone.open_workout().unwrap().movements()[0].sets()[0].set().id().clone();
        assert_eq!(
            phone.in_workout(&id, WorkoutAct::DeleteSet(set)),
            Outcome::Done(())
        );

        phone.now += 2 * 3_600_000;
        assert_eq!(phone.open_workout().unwrap().id(), &id);
    }

    #[test]
    fn a_workout_that_is_over_takes_no_set_and_no_edit_and_is_discarded_with_its_sets() {
        let mut phone = Phone::new("ended");
        let routine = phone.add_day("Big day", &["back-squat"]);
        let id = phone.start(Some(&routine));
        assert_eq!(phone.log_set(&id, "back-squat", 80.0), Outcome::Done(()));
        assert_eq!(phone.receipt(&id), None);
        let still_open = Outcome::Refused(Refused::WorkoutOpen(id.clone()));
        assert_eq!(phone.in_workout(&id, WorkoutAct::Discard), still_open);

        phone.now += 60_000;
        assert_eq!(phone.in_workout(&id, WorkoutAct::Finish), Outcome::Done(()));
        phone.now += 60_000;
        assert_eq!(phone.in_workout(&id, WorkoutAct::Finish), Outcome::Done(()));
        assert_eq!(phone.open_workout(), None);
        let finish = phone.receipt(&id).unwrap().workout().finish().unwrap();
        assert_eq!(finish.at(), EpochMillis::new(65_000));

        let finished = Outcome::Refused(Refused::WorkoutFinished(id.clone()));
        assert_eq!(phone.log_set(&id, "back-squat", 80.0), finished);
        let seen = phone.receipt(&id).unwrap().workout().plan().cloned();
        let edit = WorkoutEdit::Add(movement("deadlift"));
        assert_eq!(
            phone.in_workout(&id, WorkoutAct::Edit { seen, edit }),
            finished
        );

        assert_eq!(
            phone.in_workout(&id, WorkoutAct::Discard),
            Outcome::Done(())
        );
        assert_eq!(phone.receipt(&id), None);
        assert_eq!(
            phone.in_workout(&id, WorkoutAct::Discard),
            Outcome::Done(())
        );
        let gone = Outcome::Refused(Refused::Gone(RecordRef::Workout(id.clone())));
        assert_eq!(phone.log_set(&id, "back-squat", 80.0), gone);
        let next = phone.start(Some(&routine));
        assert_ne!(next, id);
        assert_eq!(
            phone.open_workout().unwrap().movements()[0].last_time(),
            None
        );
    }

    #[test]
    fn a_workout_is_rearranged_while_it_runs_and_its_logged_movements_stay() {
        let phone = Phone::new("rearranged");
        let routine = phone.add_day("Big day", &["back-squat", "bench-press", "deadlift"]);
        let id = phone.start(Some(&routine));
        assert_eq!(phone.log_set(&id, "back-squat", 80.0), Outcome::Done(()));

        let swap = WorkoutEdit::Swap {
            movement: movement("bench-press"),
            with: movement("overhead-press"),
        };
        assert_eq!(phone.edit(&id, swap), Outcome::Done(()));
        let order = ["deadlift", "overhead-press", "back-squat"].map(movement);
        assert_eq!(
            phone.edit(&id, WorkoutEdit::Reorder(order.to_vec())),
            Outcome::Done(())
        );
        let short = WorkoutEdit::Reorder(vec![movement("deadlift")]);
        assert_eq!(
            phone.edit(&id, short),
            Outcome::Refused(Refused::OtherMovements)
        );

        let open = phone.open_workout().unwrap();
        assert_eq!(
            walked(&open),
            [("deadlift", 0), ("overhead-press", 0), ("back-squat", 1)]
        );
        assert_eq!(selected(&open), "overhead-press");

        let logged = PlanEditRefusal::Logged(movement("back-squat"));
        let remove = |id: &str| WorkoutEdit::Remove(movement(id));
        let refused = Outcome::Refused(Refused::PlanEdit(logged));
        assert_eq!(phone.edit(&id, remove("back-squat")), refused);
        assert_eq!(phone.edit(&id, remove("overhead-press")), Outcome::Done(()));
        assert_eq!(selected(&phone.open_workout().unwrap()), "back-squat");

        // The sets and the rest a line asks for, and the person's own rest where one asks for none.
        let target = SetTarget::new(None, Some(HeldLoad::new(120.0).unwrap()));
        let retarget = WorkoutEdit::SetTargets {
            movement: movement("deadlift"),
            sets: vec![target; 3],
        };
        assert_eq!(phone.edit(&id, retarget), Outcome::Done(()));
        let own_rest = WorkoutEdit::SetRest {
            movement: movement("deadlift"),
            rest: Some(RestSeconds::new(180).unwrap()),
        };
        assert_eq!(phone.edit(&id, own_rest), Outcome::Done(()));
        let rest = GymAct::SetRest(Some(RestSeconds::new(90).unwrap()));
        assert_eq!(phone.act(rest), Outcome::Done(()));

        let open = phone.open_workout().unwrap();
        let rests = open.movements().iter().map(|movement| movement.rest().map(RestSeconds::count));
        assert_eq!(rests.collect::<Vec<_>>(), [Some(180), Some(90)]);
        let loads = open.movements()[0].expected_loads().into_iter().map(HeldLoad::kg);
        assert_eq!(loads.collect::<Vec<_>>(), [120.0; 3]);
        assert_eq!(open.is_rested(EpochMillis::new(94_999)), Some(false));
        assert_eq!(open.is_rested(EpochMillis::new(95_000)), Some(true));
    }

    #[test]
    fn a_workout_that_follows_no_plan_keeps_its_movements_and_corrects_its_sets() {
        let phone = Phone::new("unplanned");
        let id = phone.start(None);
        for added in ["back-squat", "pull-up"] {
            assert_eq!(
                phone.edit(&id, WorkoutEdit::Add(movement(added))),
                Outcome::Done(())
            );
        }
        let again = PlanEditRefusal::Repeated { edit: 0 };
        let again = Outcome::Refused(Refused::PlanEdit(again));
        assert_eq!(
            phone.edit(&id, WorkoutEdit::Add(movement("pull-up"))),
            again
        );
        let rest = WorkoutEdit::SetRest {
            movement: movement("pull-up"),
            rest: None,
        };
        assert_eq!(phone.edit(&id, rest), Outcome::Refused(Refused::PlanAbsent));

        // Only a movement that takes assistance goes below nothing.
        assert_eq!(phone.log_set(&id, "pull-up", -20.0), Outcome::Done(()));
        let floor = Outcome::Refused(Refused::SetLoadFloor);
        assert_eq!(phone.log_set(&id, "back-squat", -20.0), floor);

        let set = phone.open_workout().unwrap().movements()[1].sets()[0].set().id().clone();
        let fix = |kg: f64| {
            let load = HeldLoad::new(kg).unwrap();
            SetFix::new(set.clone(), load, 8, "Slow").unwrap()
        };
        let bound = Outcome::Refused(Refused::SetLoadBound);
        assert_eq!(
            phone.in_workout(&id, WorkoutAct::CorrectSet(fix(-2001.0))),
            bound
        );
        assert_eq!(
            phone.in_workout(&id, WorkoutAct::CorrectSet(fix(-10.0))),
            Outcome::Done(())
        );
        let open = phone.open_workout().unwrap();
        let fixed = &open.movements()[1].sets()[0];
        assert_eq!(
            (fixed.set().load().kg(), fixed.set().reps().count()),
            (-10.0, 8)
        );
        assert_eq!(fixed.note(), "Slow");

        assert_eq!(
            phone.in_workout(&id, WorkoutAct::DeleteSet(set.clone())),
            Outcome::Done(())
        );
        let open = phone.open_workout().unwrap();
        assert_eq!(walked(&open), [("back-squat", 0), ("pull-up", 0)]);
        assert_eq!(open.resting_since(), None);
    }
    #[test]
    fn a_receipt_tells_what_was_lifted_beside_the_plan_and_the_last_time() {
        let mut phone = Phone::new("receipt");
        let routine = phone.add_day("Big day", &["back-squat", "bench-press", "deadlift"]);
        let first = phone.start(Some(&routine));
        for _ in 0..4 {
            assert_eq!(phone.log_set(&first, "back-squat", 80.0), Outcome::Done(()));
        }
        assert_eq!(
            phone.in_workout(&first, WorkoutAct::Finish),
            Outcome::Done(())
        );
        let receipt = phone.receipt(&first).unwrap();
        assert!(receipt.review().record().is_none());
        // Sets logged before the clock moved stand in the order they were logged.
        let instants = receipt.movements()[0].sets().iter();
        let instants = instants.map(|noted| noted.set().completed_at().millis());
        assert_eq!(instants.collect::<Vec<_>>(), [5000, 5001, 5002, 5003]);

        phone.now += 24 * 3_600_000;
        let second = phone.start(Some(&routine));
        for kg in [90.0, 60.0, 60.0] {
            assert_eq!(phone.log_set(&second, "back-squat", kg), Outcome::Done(()));
        }
        assert_eq!(phone.log_set(&second, "pull-up", -10.0), Outcome::Done(()));
        let remove = WorkoutEdit::Remove(movement("bench-press"));
        assert_eq!(phone.edit(&second, remove), Outcome::Done(()));
        assert_eq!(
            phone.in_workout(&second, WorkoutAct::Finish),
            Outcome::Done(())
        );

        // What was lifted, what was planned and never begun, and what was taken out of the plan.
        let receipt = phone.receipt(&second).unwrap();
        let lines = receipt.movements().iter().map(|movement| {
            let changes = movement.revisions().iter().map(|revision| revision.line().change());
            (
                movement.id().as_str(),
                movement.sets().len(),
                changes.collect::<Vec<_>>(),
            )
        });
        let expected = [
            ("back-squat", 3, vec![]),
            ("pull-up", 1, vec![]),
            ("deadlift", 0, vec![]),
            ("bench-press", 0, vec![LineChange::Removed]),
        ];
        assert_eq!(lines.collect::<Vec<_>>(), expected);

        let record = receipt.review().record().unwrap();
        assert_eq!(record.movement().as_str(), "back-squat");
        let squat = receipt.movements()[0].compared().unwrap();
        assert_eq!(squat.before().unwrap().load().kg(), 80.0);
        assert_eq!(receipt.movements()[0].beside(), None);
        assert_eq!(squat.planned().unwrap(), &line("back-squat"));
        assert_eq!(receipt.movements()[2].compared(), None);

        // The routine was changed since, so nothing of this workout goes over it.
        let renamed = routine.clone().with_name(Name::new("Other day"));
        let save = RoutineSave::new(Some(routine.clone()), renamed, vec![]);
        assert_eq!(phone.act(GymAct::SaveRoutine(save)), Outcome::Done(()));
        assert_eq!(
            phone.receipt(&second).unwrap().routine_name(),
            Some("Other day")
        );
        let removed = RoutineSave::new(
            Some(phone.program().routines().all()[0].clone()),
            routine.with_entries(vec![line("deadlift")]),
            vec![],
        );
        assert_eq!(phone.act(GymAct::SaveRoutine(removed)), Outcome::Done(()));
        let receipt = phone.receipt(&second).unwrap();
        assert_eq!(
            receipt.changes().unwrap().offer(),
            PlanOffer::RoutineChanged
        );
        let program = phone.program();
        let stale = RecordRef::Routine(program.routines().all()[0].id().clone());
        let stale = Outcome::Refused(Refused::Stale(stale));
        assert_eq!(phone.in_workout(&second, WorkoutAct::KeepPlan), stale);
    }

    // Twenty sets of a workout, all in one turn.
    struct AddSets(WorkoutId);

    impl WritingFunction for AddSets {
        type Answer = Result<(), Undrafted<(), ()>>;

        fn run(self, desk: &mut WritingDesk<'_, '_>) -> Result<Drafted<Self::Answer>, TurnError> {
            let number = |number: u64| Json::Number(Number::count(number));
            let text = |text: &str| Json::String(text.into());
            let now = desk.head().now();

            let draft = (0..20).fold(Draft::new(), |draft, set| {
                let id = RecordId::named(&format!("set-{now}-{set}"));
                let set = RecordWrite::create(GymScope::SET, id)
                    .with_value("sessionId", text(self.0.as_str()))
                    .with_value("exerciseId", text("back-squat"))
                    .with_value("weightKg", number(80))
                    .with_value("reps", number(5))
                    .with_value("note", text(""))
                    .with_value("completedAt", number(now + set));
                draft.with(set)
            });

            let gym = GymScope::new()?;
            let gesture = draft.gesture(desk.store().registry(), gym.scope())?;
            Ok(Drafted::new(Ok(()), Some(gesture)))
        }
    }

    #[test]
    #[ignore = "it measures, and only a release build tells anything"]
    fn the_time_a_set_takes_after_three_hundred_workouts_is_told() {
        let mut phone = Phone::new("measured");
        for _ in 0..300 {
            phone.now += 3_600_000;
            let past = phone.start(None);
            let added = phone.gym.store.write(phone.plan(), AddSets(past.clone())).unwrap();
            assert_eq!(Acted::new(added).outcome(), Outcome::Done(()));
            phone.now += 60_000;
            assert_eq!(
                phone.in_workout(&past, WorkoutAct::Finish),
                Outcome::Done(())
            );
        }

        let id = phone.start(None);
        for _ in 0..5 {
            phone.now += 60_000;
            let set = NewSet::new(movement("back-squat"), HeldLoad::EMPTY_BAR, 5).unwrap();
            let act = GymAct::InWorkout(id.clone(), WorkoutAct::LogSet(set));
            let plan = phone.plan();

            let started = Instant::now();
            assert_eq!(
                phone.gym.act(plan, act).unwrap().outcome(),
                Outcome::Done(())
            );
            let logged = started.elapsed();

            let open = phone.open_workout().unwrap();
            println!("logged {logged:?}, on the screen {:?}", started.elapsed());
            assert_eq!(open.movements()[0].last_time().unwrap().sets().len(), 20);
        }
    }
}

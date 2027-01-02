use std::convert::Infallible;
use std::sync::Arc;

use device_coach::asked::ChatField;
use device_coach::picture::PictureBytes;
use device_kit::acts::{Acted, Held};
use device_kit::errors::StoreError;
use device_kit::store::{DataPlace, ProductStore};
use device_kit::watch::Observed;
use product_gym::ids::{MovementId, NoteId, RoutineId, ThreadId, WorkoutId};
use product_gym::movement::Seeds;
use product_gym::time::EpochMillis;
use sync_replica::clock::ClockReading;
use sync_replica::instance::presence::Presence;
use sync_replica_sqlite::function::WritePlan;

use crate::acts::{GymAct, MintId, RunAct};
use crate::coach::records::act::{Acting, CoachAct};
use crate::coach::records::chat::Chat;
use crate::coach::records::interrupt_stale_turn::{InterruptStaleTurn, ReadRunningAnswers};
use crate::coach::room::conversation::{ReadConversation, RoomConversation};
use crate::coach::room::conversation_list::{ConversationList, ReadConversations};
use crate::coach::room::setup::{ReadSetup, SetupPicture};
use crate::coach::room::typed::{ReadSentPicture, ReadTyped};
use crate::errors::{Refused, Unreadable};
use crate::history::unsent::{ReadUnsent, ReadUnsentSets, UnsentSets, UnsentWorkouts};
use crate::holding::{GymHolding, ReadHolding};
use crate::notes::{Notes, ReadNotes};
use crate::own_rows::GymRows;
use crate::picture::{GymPicture, ReadGym, Reading};
use crate::proposals::board::{ProposalBoard, ReadProposals};
use crate::records::GymScope;
use crate::seeds::SeedList;
use crate::workout::open::OpenWorkout;
use crate::workout::receipt::{ReadReceipt, WorkoutReceipt};

// The gym of a phone: its routines, its movements and its workouts, over a store of their own.
pub struct Gym {
    store: ProductStore,
    seeds: Seeds,
}

impl Gym {
    const REGISTRY: &'static str =
        include_str!("../../../../api-contract/gym/sync/gym.registry.json");

    pub fn new(place: &DataPlace, presence: Presence) -> Result<Gym, StoreError> {
        let store = ProductStore::new(place, "gym", Gym::REGISTRY, presence, Arc::new(GymRows))?;

        Ok(Gym {
            store,
            seeds: SeedList::seeds(),
        })
    }

    pub fn store(&self) -> &ProductStore {
        &self.store
    }

    pub fn picture(
        &self,
        now: EpochMillis,
        reading: Reading,
    ) -> Result<Observed<Result<Held<GymPicture>, Unreadable>>, StoreError> {
        self.store.read(ReadGym::new(&self.seeds, now, reading))
    }

    pub fn holding(&self) -> Result<Result<Option<GymHolding>, Unreadable>, StoreError> {
        Ok(self.store.read(ReadHolding)?.into_parts().0)
    }

    // The workouts that something keeps on this phone. While nothing does, no record is read for it.
    pub fn unsent_workouts(
        &self,
        app_version: &str,
    ) -> Result<Result<UnsentWorkouts, Unreadable>, StoreError> {
        if !self.store.is_held_back(app_version)? {
            return Ok(Ok(UnsentWorkouts::default()));
        }

        Ok(self.store.read(ReadUnsent)?.into_parts().0)
    }

    // The sets of the open workout that something keeps on this phone.
    pub fn unsent_sets(
        &self,
        app_version: &str,
        open: &OpenWorkout,
    ) -> Result<UnsentSets, StoreError> {
        if !self.store.is_held_back(app_version)? {
            return Ok(UnsentSets::default());
        }

        let asked = ReadUnsentSets::new(open.set_ids().cloned().collect());
        Ok(self.store.read(asked)?.into_parts().0)
    }

    pub fn notes(&self) -> Result<Observed<Result<Held<Notes>, Unreadable>>, StoreError> {
        self.store.read(ReadNotes)
    }

    // What Coach and the person's connected agents asked to change, each beside what it would change.
    pub fn proposals(
        &self,
        now: EpochMillis,
    ) -> Result<Observed<Result<Held<ProposalBoard>, Unreadable>>, StoreError> {
        self.store.read(ReadProposals::new(&self.seeds, now))
    }

    pub fn conversation(
        &self,
        id: &ThreadId,
        now: EpochMillis,
    ) -> Result<Observed<Result<Held<RoomConversation>, Unreadable>>, StoreError> {
        self.store.read(ReadConversation::new(id.clone(), &self.seeds, now))
    }

    pub fn conversations(
        &self,
        now: EpochMillis,
    ) -> Result<Observed<Result<Held<ConversationList>, Unreadable>>, StoreError> {
        self.store.read(ReadConversations::new(&self.seeds, now))
    }

    #[expect(
        clippy::type_complexity,
        reason = "an alias would hide what a read answers"
    )]
    pub fn typed(
        &self,
        chat: Chat,
    ) -> Result<Observed<Result<Held<ChatField<Chat>>, Unreadable>>, StoreError> {
        self.store.read(ReadTyped::new(chat))
    }

    // What would end each answer of Coach's that some device is still writing.
    #[expect(
        clippy::type_complexity,
        reason = "an alias would hide what a read answers"
    )]
    pub fn running_answers(
        &self,
        moment: ClockReading,
    ) -> Result<Observed<Result<Held<Vec<InterruptStaleTurn>>, Unreadable>>, StoreError> {
        self.store.read(ReadRunningAnswers::new(moment))
    }

    pub fn sent_picture(
        &self,
        picture: &str,
    ) -> Result<Observed<Result<Option<PictureBytes>, Unreadable>>, StoreError> {
        self.store.read(ReadSentPicture::new(picture))
    }

    pub fn setup(&self) -> Result<Observed<Result<Held<SetupPicture>, Unreadable>>, StoreError> {
        self.store.read(ReadSetup)
    }

    // None where the workout is not over, or not there.
    pub fn receipt(
        &self,
        id: &WorkoutId,
        now: EpochMillis,
    ) -> Result<Observed<Result<Option<WorkoutReceipt>, Unreadable>>, StoreError> {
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

    // What a turn of Coach's writes of its own, and what the person does to their conversations.
    pub fn coach_act<A>(
        &self,
        plan: WritePlan,
        act: A,
    ) -> Result<Acted<Infallible, Unreadable, A::Made>, StoreError>
    where
        A: CoachAct,
        A::Made: Clone,
    {
        let mut acting = Acting::new(act);
        let written = self.store.write_through(&plan, &mut acting)?;

        Ok(Acted::new(written.with_answer(acting.into_answer())))
    }

    pub fn seeds(&self) -> &Seeds {
        &self.seeds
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

    pub fn mint_note_id(&self, plan: WritePlan) -> Result<NoteId, StoreError> {
        let minted = self.mint(plan, GymScope::NOTE)?;
        let Ok(id) = NoteId::new(&minted) else {
            unreachable!("the registry mints a note's id by the pattern the id is held to");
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
    use device_kit::zone::ZoneTables;
    use product_gym::addresses::AppOrigin;
    use product_gym::errors::RecordRef;
    use product_gym::ids::{RoutineProposalId, WorkoutProposalId};
    use product_gym::movement::{Equipment, LoadCount, Loading, Pattern};
    use product_gym::plan::{PlanEntry, SetTarget, Targets};
    use product_gym::plan_edit::PlanEditRefusal;
    use product_gym::proposal::{Outdated, Verdict};
    use product_gym::reads::plan_changes::PlanOffer;
    use product_gym::routine::Routine;
    use product_gym::values::{HeldLoad, Name, RestSeconds, TargetReps};
    use sync_core::id::{AccountId, RecordId};
    use sync_core::json::Json;
    use sync_core::number::Number;
    use sync_replica::clock::ClockReading;
    use sync_replica_sqlite::asked::AskedRequest;
    use sync_replica_sqlite::errors::TurnError;
    use sync_replica_sqlite::function::{Drafted, WritingDesk, WritingFunction};

    use super::*;
    use crate::coach::ability::GymAbility;
    use crate::coach::refusal::Unanswered;
    use crate::coach::standing_gym::StandingGym;
    use crate::history::chart::ChartWindow;
    use crate::history::log_page::LogPage;
    use crate::history::logbook::LogReach;
    use crate::history::past::History;
    use crate::history::record::MovementRecord;
    use crate::history::weigh_ins::WeighInSave;
    use crate::movement_edit::{MovementEdit, NewMovement};
    use crate::notes::NoteSave;
    use crate::proposals::decision::{ProposalName, ProposalStanding};
    use crate::routine_save::{RoutineSave, StagedMovement};
    use crate::routines::{LastTrained, Program};
    use crate::workout::acts::WorkoutAct;
    use crate::workout::edit::WorkoutEdit;
    use crate::workout::rack_set::RackSet;
    use crate::workout::receipt::LineRevision;
    use crate::workout::sets::{NewSet, SetFix, SetValues};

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

        // To an account whose log has yet to come.
        fn sign_in(&self) {
            let request = || AskedRequest::SignIn {
                account: AccountId::new("John Doe").unwrap(),
                holds_records: Default::default(),
                answers: Default::default(),
                asks: false,
            };
            self.gym.store().change_account(request).unwrap();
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
            let set = NewSet::new(self.waiting(movement, kg));
            self.in_workout(id, WorkoutAct::LogSet(set))
        }

        // Where the rack is not in sight.
        fn log_outside(
            &self,
            id: &WorkoutId,
            movement: &str,
            kg: f64,
        ) -> Outcome<Refused, Unreadable> {
            let set = NewSet::new(self.waiting(movement, kg)).moving_on();
            self.in_workout(id, WorkoutAct::LogSet(set))
        }

        // The set that waits on the rack, or the first of a movement that is not there yet.
        fn waiting(&self, movement: &str, kg: f64) -> RackSet {
            let movement = MovementId::new(movement).unwrap();
            let open = self.open_workout();
            let on_rack = open.iter().flat_map(OpenWorkout::movements);
            let waiting = on_rack.filter(|shown| *shown.id() == movement);
            let number = waiting.map(|shown| shown.ahead()[0].number()).next().unwrap_or(1);

            RackSet::typed(movement, number, HeldLoad::new(kg).unwrap(), 5).unwrap()
        }

        fn edit(&self, id: &WorkoutId, edit: WorkoutEdit) -> Outcome<Refused, Unreadable> {
            self.in_workout(id, WorkoutAct::Edit { edit, made: None })
        }

        // A movement's line as the rack shows it.
        fn seen(&self, movement: &str) -> PlanEntry {
            let open = self.open_workout().unwrap();
            let mut on_rack = open.movements().iter();
            let shown = on_rack.find(|shown| shown.id().as_str() == movement).unwrap();
            shown.line().unwrap().clone()
        }

        fn open_workout(&self) -> Option<OpenWorkout> {
            self.held().shown().workout().unwrap().cloned()
        }

        fn receipt(&self, id: &WorkoutId) -> Option<WorkoutReceipt> {
            let read = self.gym.receipt(id, EpochMillis::new(self.now)).unwrap();
            read.into_parts().0.unwrap()
        }

        fn held(&self) -> Held<GymPicture> {
            let read = self.gym.picture(EpochMillis::new(self.now), Reading::Whole).unwrap();
            read.into_parts().0.unwrap()
        }

        fn program(&self) -> Program {
            self.held().shown().program().clone()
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

        let shown = phone.gym.picture(EpochMillis::new(phone.now), Reading::Whole).unwrap();
        let again = phone.gym.act(phone.plan(), delete).unwrap();
        assert_eq!(again.outcome(), Outcome::Done(()));
        assert!(!phone.gym.store().outdates(shown.watch()));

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
    fn a_workout_killed_in_the_middle_is_found_again_whole() {
        let mut phone = Phone::new("killed");
        let routine = phone.add_day("Big day", &["back-squat", "bench-press"]);
        let id = phone.start(Some(&routine));

        phone.now += 60_000;
        assert_eq!(
            phone.log_outside(&id, "back-squat", 80.0),
            Outcome::Done(())
        );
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

        let gone = RoutineId::new("small-day").unwrap();
        let absent = Outcome::Refused(Refused::Gone(RecordRef::Routine(gone.clone())));

        // It closes itself at its last set, and what was left in it is where the next one starts from.
        let closes_at = phone.open_workout().unwrap().closes_at();
        phone.now = closes_at.millis() - 1;
        assert!(phone.open_workout().is_some());
        phone.now = closes_at.millis();
        assert_eq!(phone.open_workout(), None);
        let closed = phone.receipt(&first).unwrap();
        assert_eq!(
            closed.workout().finish().unwrap().at(),
            EpochMillis::new(5000)
        );

        assert_eq!(phone.act(GymAct::StartWorkout(Some(gone))), absent);
        let second = phone.start(None);
        assert_ne!(second, first);
        assert_eq!(
            phone.edit(&second, WorkoutEdit::Add(movement("back-squat"))),
            Outcome::Done(())
        );
        let open = phone.open_workout().unwrap();
        assert_eq!(
            open.movements()[0].next_set().load(),
            HeldLoad::new(80.0).unwrap()
        );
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
        let edit = WorkoutEdit::Add(movement("deadlift"));
        assert_eq!(phone.edit(&id, edit), finished);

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

    // The account may hold a later one, which is still on its way to this phone.
    #[test]
    fn the_last_time_is_told_only_once_the_whole_log_is_here() {
        let mut phone = Phone::new("last_time_partial");
        let routine = phone.add_day("Big day", &["back-squat"]);
        let first = phone.start(Some(&routine));
        assert_eq!(phone.log_set(&first, "back-squat", 80.0), Outcome::Done(()));
        phone.now += 60_000;
        assert_eq!(
            phone.in_workout(&first, WorkoutAct::Finish),
            Outcome::Done(())
        );
        phone.start(Some(&routine));

        // By the part that a person sees first, and by all of it.
        let told = || {
            [Reading::First, Reading::Whole].map(|reading| {
                let read = phone.gym.picture(EpochMillis::new(phone.now), reading).unwrap();
                let held = read.into_parts().0.unwrap();
                let shown = held.shown();
                let open = shown.workout().unwrap().unwrap();
                (shown.log_reach(), open.movements()[0].last_time().is_some())
            })
        };
        assert_eq!(
            told(),
            [(LogReach::NotReadYet, true), (LogReach::Whole, true)]
        );

        phone.sign_in();

        assert_eq!(
            told(),
            [(LogReach::NotReadYet, false), (LogReach::NotWhole, false)]
        );
        assert!(!phone.held().shown().is_whole());
    }

    #[test]
    fn a_workout_is_rearranged_while_it_runs_and_its_logged_movements_stay() {
        let mut phone = Phone::new("rearranged");
        let routine = phone.add_day("Big day", &["back-squat", "bench-press", "deadlift"]);
        let id = phone.start(Some(&routine));
        assert_eq!(
            phone.log_outside(&id, "back-squat", 80.0),
            Outcome::Done(())
        );

        let heavy = SetTarget::new(None, Some(HeldLoad::new(120.0).unwrap()));
        let swap = WorkoutEdit::Swap {
            seen: phone.seen("bench-press"),
            targets: Targets::new(Some(vec![heavy; 2]), None),
            with: movement("overhead-press"),
        };
        assert_eq!(phone.edit(&id, swap.clone()), Outcome::Done(()));
        assert_eq!(
            phone.seen("overhead-press").targets().sets(),
            Some(&[heavy; 2][..])
        );
        let stale = Refused::Stale(RecordRef::Workout(id.clone()));
        assert_eq!(phone.edit(&id, swap), Outcome::Refused(stale.clone()));

        let to = |id: &str, to: usize| WorkoutEdit::Move {
            movement: movement(id),
            to,
        };
        assert_eq!(phone.edit(&id, to("back-squat", 9)), Outcome::Done(()));
        assert_eq!(phone.edit(&id, to("deadlift", 0)), Outcome::Done(()));
        let absent = Refused::NotInWorkout(movement("pull-up"));
        assert_eq!(
            phone.edit(&id, to("pull-up", 0)),
            Outcome::Refused(absent.clone())
        );
        let open = phone.open_workout().unwrap();
        assert_eq!(
            walked(&open),
            [("deadlift", 0), ("overhead-press", 0), ("back-squat", 1)]
        );
        assert_eq!(selected(&open), "overhead-press");

        // It stays hidden through what is done to it and the end of the app, until it is looked at again.
        let stand_at = |id: Option<&str>, is_hidden: bool| WorkoutEdit::StandAt {
            movement: id.map(movement),
            is_hidden,
            dialled: None,
        };
        assert_eq!(
            phone.edit(&id, stand_at(Some("deadlift"), true)),
            Outcome::Done(())
        );
        assert_eq!(phone.edit(&id, stand_at(None, true)), Outcome::Done(()));
        assert_eq!(phone.log_set(&id, "back-squat", 80.0), Outcome::Done(()));
        phone.gym = Phone::open(&phone.root);
        let open = phone.open_workout().unwrap();
        assert_eq!((selected(&open), open.is_hidden()), ("deadlift", true));
        let away = stand_at(Some("pull-up"), false);
        assert_eq!(phone.edit(&id, away), Outcome::Refused(absent));
        assert_eq!(
            phone.edit(&id, stand_at(Some("overhead-press"), false)),
            Outcome::Done(())
        );
        assert!(!phone.open_workout().unwrap().is_hidden());

        let logged = PlanEditRefusal::Logged(movement("back-squat"));
        let remove = |id: &str| WorkoutEdit::Remove(movement(id));
        let refused = Outcome::Refused(Refused::PlanEdit(logged));
        assert_eq!(phone.edit(&id, remove("back-squat")), refused);
        assert_eq!(phone.edit(&id, remove("overhead-press")), Outcome::Done(()));
        assert_eq!(selected(&phone.open_workout().unwrap()), "back-squat");

        // The sets and the rest a line asks for, over the line as it was seen, and the person's own rest where one asks for none.
        let seen = phone.seen("deadlift");
        let own_rest = Some(RestSeconds::new(180).unwrap());
        let retarget = WorkoutEdit::Retarget {
            seen,
            targets: Targets::new(Some(vec![heavy; 3]), own_rest),
        };
        assert_eq!(phone.edit(&id, retarget.clone()), Outcome::Done(()));
        assert_eq!(phone.edit(&id, retarget), Outcome::Refused(stale));
        let rest = GymAct::SetRest(Some(RestSeconds::new(90).unwrap()));
        assert_eq!(phone.act(rest), Outcome::Done(()));

        let open = phone.open_workout().unwrap();
        let rests = open.movements().iter().map(|movement| movement.rest().map(RestSeconds::count));
        assert_eq!(rests.collect::<Vec<_>>(), [Some(180), Some(90)]);
        let line = Targets::new(Some(vec![heavy; 3]), own_rest);
        assert_eq!(phone.seen("deadlift").targets(), &line);
    }

    #[test]
    fn a_movement_made_for_a_workout_is_kept_with_it_or_not_at_all() {
        let phone = Phone::new("made");
        let routine = phone.add_day("Big day", &["back-squat", "deadlift"]);
        let id = phone.start(Some(&routine));
        assert_eq!(phone.log_set(&id, "back-squat", 80.0), Outcome::Done(()));
        let new = |name: &str| {
            let new_id = phone.gym.mint_movement_id(phone.plan()).unwrap();
            let single = Loading::new(Equipment::Dumbbell, 1).unwrap();
            NewMovement::new(new_id, name, Pattern::Press, single, None).unwrap()
        };
        let swap = |of: &str, made: &NewMovement| WorkoutAct::Edit {
            edit: WorkoutEdit::Swap {
                seen: phone.seen(of),
                targets: phone.seen(of).targets().clone(),
                with: made.id().clone(),
            },
            made: Some(made.clone()),
        };

        let press = new("Big press");
        let logged = PlanEditRefusal::Logged(movement("back-squat"));
        let refused = Outcome::Refused(Refused::PlanEdit(logged));
        assert_eq!(phone.in_workout(&id, swap("back-squat", &press)), refused);
        assert!(phone.found("big press").is_empty());

        assert_eq!(
            phone.in_workout(&id, swap("deadlift", &press)),
            Outcome::Done(())
        );
        let row = new("Big row");
        let add = WorkoutAct::Edit {
            edit: WorkoutEdit::Add(row.id().clone()),
            made: Some(row.clone()),
        };
        assert_eq!(phone.in_workout(&id, add), Outcome::Done(()));
        let program = phone.program();
        let kept = program.catalogue().find(press.id()).unwrap();
        assert_eq!(kept, &press.movement());
        assert_eq!(
            walked(&phone.open_workout().unwrap()),
            [
                ("back-squat", 1),
                (press.id().as_str(), 0),
                (row.id().as_str(), 0)
            ]
        );
    }

    #[test]
    fn a_set_is_logged_once_and_only_while_it_is_the_one_that_waits() {
        let phone = Phone::new("waiting");
        let routine = phone.add_day("Big day", &["back-squat"]);
        let id = phone.start(Some(&routine));
        let set = |number: usize| {
            let set = RackSet::typed(movement("back-squat"), number, HeldLoad::EMPTY_BAR, 5);
            phone.in_workout(&id, WorkoutAct::LogSet(NewSet::new(set.unwrap())))
        };
        let other = Outcome::Refused(Refused::OtherSet(movement("back-squat")));

        assert_eq!(set(2), other);
        assert_eq!(set(1), Outcome::Done(()));
        assert_eq!(set(1), other);
        assert_eq!(walked(&phone.open_workout().unwrap()), [("back-squat", 1)]);

        // Once its only set is deleted, the movement may leave the workout again.
        let logged = phone.open_workout().unwrap().movements()[0].sets()[0].set().id().clone();
        let delete = WorkoutAct::DeleteSet(logged);
        assert_eq!(phone.in_workout(&id, delete), Outcome::Done(()));
        let remove = WorkoutEdit::Remove(movement("back-squat"));
        assert_eq!(phone.edit(&id, remove), Outcome::Done(()));
        assert!(walked(&phone.open_workout().unwrap()).is_empty());
    }

    // The rack shows what is drawn, so the set that waits there is the one after the last that is drawn.
    #[test]
    fn a_set_is_logged_in_the_place_of_one_whose_deletion_may_still_be_undone() {
        let phone = Phone::new("held_set");
        let routine = phone.add_day("Big day", &["back-squat"]);
        let id = phone.start(Some(&routine));
        for _ in 0..2 {
            assert_eq!(phone.log_set(&id, "back-squat", 80.0), Outcome::Done(()));
        }

        let open = phone.open_workout().unwrap();
        let deletion = HeldDeletion {
            type_name: GymScope::SET,
            id: open.movements()[0].sets()[1].set().id().as_str().to_owned(),
        };
        phone.gym.store.write(phone.plan(), deletion).unwrap();
        assert_eq!(walked(&phone.open_workout().unwrap()), [("back-squat", 1)]);

        assert_eq!(phone.log_set(&id, "back-squat", 90.0), Outcome::Done(()));
        let open = phone.open_workout().unwrap();
        let loads = open.movements()[0].sets().iter().map(|set| set.set().load().kg());
        assert_eq!(loads.collect::<Vec<_>>(), [80.0, 90.0]);
    }

    #[test]
    fn a_set_moves_the_walk_on_only_where_the_rack_is_not_in_sight() {
        let phone = Phone::new("moves_on");
        let target = SetTarget::new(None, None);
        let lines = ["back-squat", "bench-press", "deadlift"].map(|id| {
            let sets = Targets::new(Some(vec![target; 2]), None);
            PlanEntry::new(movement(id), sets)
        });
        let day = phone.gym.mint_routine_id(phone.plan()).unwrap();
        let day = Routine::new(day, Name::new("Big day"), lines.to_vec());
        let save = RoutineSave::new(None, day.clone(), vec![]);
        assert_eq!(phone.act(GymAct::SaveRoutine(save)), Outcome::Done(()));
        let id = phone.start(Some(&day));
        let at = || selected(&phone.open_workout().unwrap()).to_owned();

        assert_eq!(
            phone.log_outside(&id, "back-squat", 80.0),
            Outcome::Done(())
        );
        assert_eq!(at(), "back-squat");
        assert_eq!(phone.log_set(&id, "back-squat", 80.0), Outcome::Done(()));
        assert_eq!(at(), "back-squat");
        // Past its plan it goes on for as long as the lifter does.
        assert_eq!(
            phone.log_outside(&id, "back-squat", 80.0),
            Outcome::Done(())
        );
        assert_eq!(at(), "back-squat");

        let bench = WorkoutEdit::StandAt {
            movement: Some(movement("bench-press")),
            is_hidden: true,
            dialled: None,
        };
        assert_eq!(phone.edit(&id, bench), Outcome::Done(()));
        for expected in ["bench-press", "deadlift"] {
            assert_eq!(
                phone.log_outside(&id, "bench-press", 60.0),
                Outcome::Done(())
            );
            assert_eq!(at(), expected);
        }
        assert!(phone.open_workout().unwrap().is_hidden());
    }

    #[test]
    fn the_numbers_a_person_dialled_wait_with_their_set_and_go_once_it_is_logged() {
        let mut phone = Phone::new("dialled");
        let routine = phone.add_day("Big day", &["back-squat", "bench-press"]);
        let id = phone.start(Some(&routine));
        let dial = |movement_id: &str, number: usize, kg: f64| WorkoutEdit::StandAt {
            movement: Some(movement(movement_id)),
            is_hidden: false,
            dialled: Some(
                RackSet::typed(movement(movement_id), number, HeldLoad::new(kg).unwrap(), 3)
                    .unwrap(),
            ),
        };
        let next = |phone: &Phone| -> Vec<(usize, f64, u32)> {
            let open = phone.open_workout().unwrap();
            let sets = open.movements().iter().map(|movement| movement.next_set());
            sets.map(|set| (set.number(), set.load().kg(), set.reps().count())).collect()
        };

        assert_eq!(
            phone.edit(&id, dial("back-squat", 1, 92.5)),
            Outcome::Done(())
        );
        phone.gym = Phone::open(&phone.root);
        assert_eq!(next(&phone), [(1, 92.5, 3), (1, 80.0, 5)]);

        // What could not be logged as it stands is not offered, and the person is where they went all the same.
        for refused in [dial("bench-press", 2, 60.0), dial("bench-press", 1, -5.0)] {
            assert_eq!(phone.edit(&id, refused), Outcome::Done(()));
            assert_eq!(selected(&phone.open_workout().unwrap()), "bench-press");
            assert_eq!(next(&phone), [(1, 80.0, 5), (1, 80.0, 5)]);
        }

        // Logged and deleted, the set waits again as the plan asks for it.
        assert_eq!(
            phone.edit(&id, dial("back-squat", 1, 92.5)),
            Outcome::Done(())
        );
        assert_eq!(phone.log_set(&id, "back-squat", 92.5), Outcome::Done(()));
        assert_eq!(next(&phone)[0], (2, 92.5, 5));
        // Nor do the numbers dialled for the second set pass to the first.
        assert_eq!(
            phone.edit(&id, dial("back-squat", 2, 97.5)),
            Outcome::Done(())
        );
        assert_eq!(next(&phone)[0], (2, 97.5, 3));
        let logged = phone.open_workout().unwrap().movements()[0].sets()[0].set().id().clone();
        let delete = WorkoutAct::DeleteSet(logged);
        assert_eq!(phone.in_workout(&id, delete), Outcome::Done(()));
        assert_eq!(next(&phone)[0], (1, 80.0, 5));
    }

    // The start of a workout is no training yet, and one that is deleted was none. An account may hold a later one, which is still on its way.
    #[test]
    fn a_routine_goes_to_the_front_of_the_list_when_its_workout_is_finished() {
        let mut phone = Phone::new("listed");
        let listed = |phone: &Phone| -> Vec<(String, LastTrained)> {
            let gym = phone.held();
            let listed = gym.shown().listed_routines().into_iter();
            listed
                .map(|listed| {
                    let name = listed.routine().name().as_str().to_owned();
                    (name, listed.last_trained())
                })
                .collect()
        };
        let small = phone.add_routine("Small day", 0);
        let big = phone.add_routine("Big day", 1);
        let never = [
            ("Small day".to_owned(), LastTrained::Never),
            ("Big day".to_owned(), LastTrained::Never),
        ];
        assert_eq!(listed(&phone), never);

        let began = phone.now;
        let workout = phone.start(Some(&big));
        assert_eq!(listed(&phone), never);
        phone.now += 60_000;
        let finish = |phone: &Phone, id: &WorkoutId| phone.in_workout(id, WorkoutAct::Finish);
        assert_eq!(finish(&phone, &workout), Outcome::Done(()));
        let big_first = [
            (
                "Big day".to_owned(),
                LastTrained::At(EpochMillis::new(began)),
            ),
            ("Small day".to_owned(), LastTrained::Never),
        ];
        assert_eq!(listed(&phone), big_first);

        let later = phone.start(Some(&small));
        phone.now += 60_000;
        assert_eq!(finish(&phone, &later), Outcome::Done(()));
        assert_eq!(listed(&phone)[0].0, "Small day");
        let discard = phone.in_workout(&later, WorkoutAct::Discard);
        assert_eq!(discard, Outcome::Done(()));
        assert_eq!(listed(&phone), big_first);

        phone.sign_in();
        assert_eq!(
            listed(&phone),
            [
                ("Small day".to_owned(), LastTrained::NotKnown),
                ("Big day".to_owned(), LastTrained::NotKnown),
            ]
        );
    }

    #[test]
    fn the_routine_at_hand_is_the_one_trained_last_of_those_still_kept() {
        let mut phone = Phone::new("at_hand");
        let at_hand = |phone: &Phone| -> Option<String> {
            let gym = phone.held();
            gym.shown().routine_at_hand().map(|routine| routine.name().as_str().to_owned())
        };
        assert_eq!(at_hand(&phone), None);

        phone.add_routine("First day", 0);
        let second = phone.add_routine("Second day", 1);
        let third = phone.add_routine("Third day", 2);
        assert_eq!(at_hand(&phone).as_deref(), Some("First day"));

        for trained in [Some(&second), Some(&third), None] {
            phone.now += 60_000;
            let id = phone.start(trained);
            assert_eq!(phone.in_workout(&id, WorkoutAct::Finish), Outcome::Done(()));
        }
        assert_eq!(at_hand(&phone).as_deref(), Some("Third day"));

        for (deleted, left) in [(third, "Second day"), (second, "First day")] {
            let delete = GymAct::DeleteRoutine(deleted.id().clone());
            assert_eq!(phone.act(delete), Outcome::Done(()));
            assert_eq!(at_hand(&phone).as_deref(), Some(left));
        }
    }

    #[test]
    fn the_sets_ahead_are_told_with_what_is_aimed_at() {
        let phone = Phone::new("ahead");
        let target = |reps: i64, kg: Option<f64>| {
            let load = kg.map(|kg| HeldLoad::new(kg).unwrap());
            SetTarget::new(Some(TargetReps::new(reps).unwrap()), load)
        };
        let ramp = vec![target(5, Some(80.0)), target(3, Some(90.0))];
        let lines = [
            ("back-squat", Some(ramp)),
            ("bench-press", Some(vec![target(5, None)])),
            ("deadlift", None),
        ];
        let lines = lines.map(|(id, sets)| PlanEntry::new(movement(id), Targets::new(sets, None)));
        let day = phone.gym.mint_routine_id(phone.plan()).unwrap();
        let day = Routine::new(day, Name::new("Big day"), lines.to_vec());
        let save = RoutineSave::new(None, day.clone(), vec![]);
        assert_eq!(phone.act(GymAct::SaveRoutine(save)), Outcome::Done(()));

        let id = phone.start(Some(&day));
        let ahead = || {
            let open = phone.open_workout().unwrap();
            let told = open.movements().iter().map(|movement| {
                let sets = movement.ahead().into_iter().map(|set| {
                    let load = set.aim().map(|aim| aim.load().map(HeldLoad::kg));
                    (set.number(), load)
                });
                let state = (movement.planned_sets(), movement.is_done());
                (sets.collect::<Vec<_>>(), state, movement.may_change())
            });
            told.collect::<Vec<_>>()
        };
        let known = |kg: f64| Some(Some(kg));
        assert_eq!(
            ahead(),
            [
                (
                    vec![(1, known(80.0)), (2, known(90.0))],
                    (Some(2), false),
                    true
                ),
                (vec![(1, Some(None))], (Some(1), false), true),
                (vec![(1, None)], (None, false), true),
            ]
        );

        for logged in ["back-squat", "bench-press", "deadlift"] {
            assert_eq!(phone.log_set(&id, logged, 60.0), Outcome::Done(()));
        }
        assert_eq!(
            ahead(),
            [
                (vec![(2, known(90.0))], (Some(2), false), false),
                (vec![(2, None)], (Some(1), true), false),
                (vec![(2, None)], (None, false), false),
            ]
        );

        // The next time the press has a load to aim at.
        assert_eq!(phone.in_workout(&id, WorkoutAct::Finish), Outcome::Done(()));
        phone.start(Some(&day));
        assert_eq!(ahead()[1].0, [(1, known(60.0))]);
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
        let retarget = WorkoutEdit::Retarget {
            seen: line("pull-up"),
            targets: Targets::default(),
        };
        assert_eq!(
            phone.edit(&id, retarget),
            Outcome::Refused(Refused::PlanAbsent)
        );

        // Only a movement that takes assistance goes below nothing.
        let open = phone.open_workout().unwrap();
        assert!(open.movements().iter().all(|movement| !movement.may_change()));
        assert_eq!(phone.log_set(&id, "pull-up", -20.0), Outcome::Done(()));
        let floor = Outcome::Refused(Refused::SetLoadFloor);
        assert_eq!(phone.log_set(&id, "back-squat", -20.0), floor);

        let set = phone.open_workout().unwrap().movements()[1].sets()[0].set().id().clone();
        let values = |kg: f64, reps: i64, note: &str| {
            SetValues::new(HeldLoad::new(kg).unwrap(), reps, note).unwrap()
        };
        let fix = |kg: f64| {
            let opened = values(-20.0, 5, "");
            SetFix::new(set.clone(), opened, values(kg, 8, "Slow")).unwrap()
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

        // Said again it changes nothing, and another correction is over a set that is no longer so.
        let again = phone.in_workout(&id, WorkoutAct::CorrectSet(fix(-10.0)));
        assert_eq!(again, Outcome::Done(()));
        let stale = Refused::Stale(RecordRef::Set(set.clone()));
        let other = phone.in_workout(&id, WorkoutAct::CorrectSet(fix(-15.0)));
        assert_eq!(other, Outcome::Refused(stale));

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
        assert!(receipt.is_first());
        assert_eq!(receipt.minutes(), 1);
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
        let sets = phone.seen("deadlift").targets().sets().unwrap().to_vec();
        let longer = [sets.clone(), sets.clone()].concat();
        let rest = Some(RestSeconds::new(90).unwrap());
        let retarget = WorkoutEdit::Retarget {
            seen: phone.seen("deadlift"),
            targets: Targets::new(Some(longer.clone()), rest),
        };
        assert_eq!(phone.edit(&second, retarget), Outcome::Done(()));
        assert_eq!(
            phone.in_workout(&second, WorkoutAct::Finish),
            Outcome::Done(())
        );

        // What was lifted, what was planned and never begun, and what was taken out of the plan.
        let receipt = phone.receipt(&second).unwrap();
        let lines = receipt.movements().iter().map(|movement| {
            (
                movement.id().as_str(),
                movement.sets().len(),
                movement.revisions().to_vec(),
            )
        });
        let longer = LineRevision::AllSets {
            before: sets,
            after: longer,
        };
        let rested = LineRevision::Rest {
            before: None,
            after: rest,
        };
        let expected = [
            ("back-squat", 3, vec![]),
            ("pull-up", 1, vec![]),
            ("deadlift", 0, vec![longer, rested]),
            ("bench-press", 0, vec![LineRevision::Removed]),
        ];
        assert_eq!(lines.collect::<Vec<_>>(), expected);

        assert!(!receipt.is_first());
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
    #[derive(Clone)]
    struct AddSets {
        workout: WorkoutId,
        reps: u64,
    }

    impl WritingFunction for AddSets {
        type Answer = Result<(), Undrafted<(), ()>>;

        fn run(self, desk: &mut WritingDesk<'_, '_>) -> Result<Drafted<Self::Answer>, TurnError> {
            let number = |number: u64| Json::Number(Number::count(number));
            let text = |text: &str| Json::String(text.into());
            let now = desk.head().now();

            let draft = (0..20).fold(Draft::new(), |draft, set| {
                let id = RecordId::named(&format!("set-{now}-{set}"));
                let set = RecordWrite::create(GymScope::SET, id)
                    .with_value("sessionId", text(self.workout.as_str()))
                    .with_value("exerciseId", text("back-squat"))
                    .with_value("weightKg", number(80))
                    .with_value("reps", number(self.reps))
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
    fn a_set_that_nobody_can_read_hides_the_workout_and_leaves_the_routines() {
        let phone = Phone::new("unreadable");
        let routine = phone.add_day("Big day", &["back-squat"]);
        let id = phone.start(Some(&routine));
        let unread = AddSets {
            workout: id,
            reps: 0,
        };
        let added = phone.gym.store.write(phone.plan(), unread).unwrap();
        assert_eq!(Acted::new(added).outcome(), Outcome::Done(()));

        let gym = phone.held();
        assert!(gym.shown().workout().is_err());
        assert_eq!(gym.shown().program().routines().all().len(), 1);
    }

    // A call of Coach's over the store, and what it writes in the same turn. It answers what the model reads, or the refusal's name.
    #[derive(Clone)]
    struct Ask {
        ability: GymAbility,
        input: String,
    }

    impl WritingFunction for Ask {
        type Answer = String;

        fn run(self, desk: &mut WritingDesk<'_, '_>) -> Result<Drafted<String>, TurnError> {
            let now = EpochMillis::new(desk.head().now());
            let input = Json::parse(self.input.as_bytes()).unwrap();
            let app = AppOrigin::new("https://example.test");

            let seeds = SeedList::seeds();
            let gym = StandingGym::read(desk.store(), &seeds, now).unwrap();
            let answer = match self.ability.answer(&input, &gym, &app) {
                Ok(answer) => answer,
                Err(Unanswered::Refused(refusal)) => {
                    return Ok(Drafted::new(refusal.outcome().name().to_owned(), None));
                }
                Err(Unanswered::AsksService(link)) => {
                    unreachable!("no call here asks for a link: {link:?}")
                }
                Err(Unanswered::Unreadable(unreadable)) => {
                    return Ok(Drafted::new(unreadable.to_string(), None));
                }
            };

            let told = answer.result().unwrap().as_str().to_owned();
            let gym = GymScope::new()?;
            let gesture = answer
                .into_write()
                .map(|draft| draft.gesture(desk.store().registry(), gym.scope()).unwrap());
            Ok(Drafted::new(told, gesture))
        }
    }

    impl Phone {
        fn ask(&self, ability: GymAbility, input: &str) -> String {
            let input = input.to_owned();
            let written = self.gym.store.write(self.plan(), Ask { ability, input }).unwrap();
            written.answer().clone()
        }
    }

    #[test]
    fn a_proposal_over_a_routine_the_account_never_saw_waits_on_it_and_is_answered_again_as_it_stands()
     {
        let phone = Phone::new("coach_proposes");
        let routine = phone.add_day("Big day", &["back-squat"]);
        let id = routine.id().as_str();
        let change = format!(
            r#"{{"id":"proposal-1","routineId":"{id}","entries":[{{"exerciseId":"front-squat"}}],"removes":["back-squat"],"summary":"Small change"}}"#
        );

        let proposed = phone.ask(GymAbility::ProposeRoutineChange, &change);
        assert!(proposed.contains(r#""baseName":"Big day""#), "{proposed}");
        assert_eq!(
            phone.ask(GymAbility::ProposeRoutineChange, &change),
            proposed
        );
        let program = phone.ask(GymAbility::ListRoutines, "{}");
        assert_eq!(
            program.matches(r#""pendingProposal":{"changeCount":2,"id":"proposal-1""#).count(),
            1,
            "{program}"
        );
        assert_eq!(phone.routine_names(), ["Big day"]);

        assert_eq!(
            phone.act(GymAct::DeleteRoutine(routine.id().clone())),
            Outcome::Done(())
        );
        let removal = format!(r#"{{"id":"proposal-2","routineId":"{id}"}}"#);
        assert_eq!(
            phone.ask(GymAbility::ProposeRoutineRemoval, &removal),
            "refused"
        );
        let anew = format!(
            r#"{{"id":"{id}","name":"Big day","position":0,"entries":[{{"exerciseId":"back-squat","sets":[{{"reps":5,"weightKg":80}}]}}]}}"#
        );
        assert_eq!(phone.ask(GymAbility::CreateRoutine, &anew), "refused");
    }

    #[test]
    fn notes_land_below_each_other_and_one_asked_twice_is_one() {
        let phone = Phone::new("coach_notes");
        let first = r#"{"id":"note-0001","title":"Big note","body":"First"}"#;
        let second = r#"{"id":"note-0002","title":"Small note","body":"Second"}"#;

        let saved = r#"{"note":{"body":"First","id":"note-0001","position":0,"title":"Big note"},"saved":true}"#;
        assert_eq!(phone.ask(GymAbility::SaveNote, first), saved);
        phone.ask(GymAbility::SaveNote, second);
        assert_eq!(phone.ask(GymAbility::SaveNote, first), saved);

        assert_eq!(
            phone.ask(GymAbility::ListNotes, "{}"),
            r#"{"notes":[{"body":"First","id":"note-0001","position":0,"title":"Big note"},{"body":"Second","id":"note-0002","position":1,"title":"Small note"}]}"#
        );
    }

    impl Phone {
        fn decide(&self, proposal: &ProposalName, said: Verdict) -> Outcome<Refused, Unreadable> {
            self.act(GymAct::DecideProposal(proposal.clone(), said))
        }

        fn proposals(&self) -> ProposalBoard {
            let read = self.gym.proposals(EpochMillis::new(self.now)).unwrap();
            read.into_parts().0.unwrap().shown().clone()
        }

        fn standing(&self, proposal: &ProposalName) -> ProposalStanding {
            self.proposals().find(proposal).unwrap().standing()
        }

        fn note_titles(&self) -> Vec<String> {
            let read = self.gym.notes().unwrap().into_parts().0.unwrap();
            let notes = read.shown().all().iter();
            notes.map(|note| note.title().as_str().to_owned()).collect()
        }

        fn propose_change(&self, id: &str, routine: &Routine, movement: &str) -> ProposalName {
            let change = format!(
                r#"{{"id":"{id}","routineId":"{}","entries":[{{"exerciseId":"{movement}"}}],"removes":["back-squat"],"summary":"Small change"}}"#,
                routine.id().as_str()
            );
            let proposed = self.ask(GymAbility::ProposeRoutineChange, &change);
            assert!(proposed.contains(id), "{proposed}");
            ProposalName::Routine(RoutineProposalId::new(id).unwrap())
        }
    }

    #[test]
    fn a_proposal_changes_its_routine_once_a_person_applies_it_and_keeps_what_it_changed() {
        let mut phone = Phone::new("applied");
        let routine = phone.add_day("Big day", &["back-squat"]);
        let proposal = phone.propose_change("proposal-1", &routine, "front-squat");
        assert_eq!(phone.standing(&proposal), ProposalStanding::Waiting);
        let board = phone.proposals();
        assert_eq!(board.waiting_on(routine.id()).unwrap().name(), &proposal);

        phone.now = 6000;
        assert_eq!(phone.decide(&proposal, Verdict::Apply), Outcome::Done(()));

        phone.gym = Phone::open(&phone.root);
        let program = phone.program();
        let changed = program.routines().find(routine.id()).unwrap();
        let movements = changed.entries().iter().map(|line| line.movement().as_str());
        assert_eq!(movements.collect::<Vec<&str>>(), ["front-squat"]);
        assert_eq!(changed.name().as_str(), "Big day");

        let board = phone.proposals();
        let card = board.find(&proposal).unwrap();
        assert_eq!(card.standing(), ProposalStanding::Decided(Verdict::Apply));
        assert_eq!(card.settled_at(), Some(EpochMillis::new(6000)));
        // No account is asked, so none is waited for.
        assert_eq!(card.sent(), None);
        assert_eq!(card.change_count(), Some(2));
        assert_eq!(board.waiting_on(routine.id()), None);

        phone.now = 7000;
        assert_eq!(phone.decide(&proposal, Verdict::Apply), Outcome::Done(()));
        assert_eq!(phone.proposals(), board);
        assert_eq!(
            phone.decide(&proposal, Verdict::Dismiss),
            Outcome::Refused(Refused::ProposalSettled(Verdict::Apply))
        );
    }

    #[test]
    fn a_proposal_over_what_changed_since_says_so_and_writes_nothing() {
        let phone = Phone::new("outdated");
        let routine = phone.add_day("Big day", &["back-squat"]);
        let first = phone.propose_change("proposal-1", &routine, "front-squat");
        let second = phone.propose_change("proposal-2", &routine, "bench-press");
        let refused = |reason| Outcome::Refused(Refused::ProposalOutdated(reason));
        assert_eq!(
            phone.decide(&first, Verdict::Apply),
            refused(Outdated::Replaced)
        );
        assert_eq!(phone.standing(&second), ProposalStanding::Waiting);

        let renamed = routine.clone().with_name(Name::new("Small day"));
        let there = RoutineSave::new(Some(routine.clone()), renamed.clone(), vec![]);
        assert_eq!(phone.act(GymAct::SaveRoutine(there)), Outcome::Done(()));
        let back = RoutineSave::new(Some(renamed), routine.clone(), vec![]);
        assert_eq!(phone.act(GymAct::SaveRoutine(back)), Outcome::Done(()));

        let board = phone.proposals();
        assert_eq!(
            phone.decide(&second, Verdict::Apply),
            refused(Outdated::RoutineChanged)
        );
        assert_eq!(phone.proposals(), board);
        let program = phone.program();
        assert_eq!(program.routines().find(routine.id()), Some(&routine));

        let third = phone.propose_change("proposal-3", &routine, "front-squat");
        let delete = GymAct::DeleteRoutine(routine.id().clone());
        assert_eq!(phone.act(delete), Outcome::Done(()));
        let gone = RecordRef::Routine(routine.id().clone());
        assert_eq!(
            phone.decide(&third, Verdict::Apply),
            Outcome::Refused(Refused::Gone(gone))
        );
        assert_eq!(phone.decide(&third, Verdict::Dismiss), Outcome::Done(()));
        assert_eq!(
            phone.standing(&third),
            ProposalStanding::Decided(Verdict::Dismiss)
        );
    }

    #[test]
    fn a_workout_takes_a_proposal_to_its_plan_until_what_it_changes_is_logged() {
        let phone = Phone::new("workout_proposals");
        let routine = phone.add_day("Big day", &["back-squat", "bench-press"]);
        let workout = phone.start(Some(&routine));
        let propose = |id: &str, movements: [&str; 2], removed: &str| {
            let [first, second] = movements;
            let change = format!(
                r#"{{"id":"{id}","sessionId":"{}","entries":[{{"exerciseId":"{first}","sets":[{{"reps":5,"weightKg":80}}]}},{{"exerciseId":"{second}","sets":[{{"reps":5,"weightKg":80}}]}}],"removes":["{removed}"],"summary":"Small change"}}"#,
                workout.as_str()
            );
            let proposed = phone.ask(GymAbility::ProposeWorkoutChange, &change);
            assert!(proposed.contains(id), "{proposed}");
            ProposalName::Workout(WorkoutProposalId::new(id).unwrap())
        };

        let swap = propose("proposal-1", ["back-squat", "front-squat"], "bench-press");
        assert_eq!(phone.decide(&swap, Verdict::Apply), Outcome::Done(()));
        let open = phone.open_workout().unwrap();
        assert_eq!(walked(&open), [("back-squat", 0), ("front-squat", 0)]);

        let board = phone.proposals();
        assert_eq!(board.find(&swap).unwrap().change_count(), Some(2));
        assert_eq!(phone.decide(&swap, Verdict::Apply), Outcome::Done(()));

        let late = propose("proposal-2", ["bench-press", "front-squat"], "back-squat");
        assert_eq!(
            phone.log_set(&workout, "back-squat", 80.0),
            Outcome::Done(())
        );
        let board = phone.proposals();
        let card = board.find(&late).unwrap();
        assert_eq!(card.logged_since(), Some(&movement("back-squat")));
        assert_eq!(
            phone.decide(&late, Verdict::Apply),
            Outcome::Refused(Refused::ProposalOutdated(Outdated::WorkoutMoved))
        );
        let open = phone.open_workout().unwrap();
        assert_eq!(walked(&open), [("back-squat", 1), ("front-squat", 0)]);
    }

    #[test]
    fn a_person_keeps_notes_puts_them_in_order_and_deletes_them_for_good() {
        let mut phone = Phone::new("notes");
        let save = |title: &str| {
            let id = phone.gym.mint_note_id(phone.plan()).unwrap();
            let save = NoteSave::create(id.clone(), title, "Some words");
            assert_eq!(phone.act(GymAct::SaveNote(save)), Outcome::Done(()));
            id
        };
        let first = save("First");
        let second = save("Second");
        let third = save("Third");
        assert_eq!(phone.note_titles(), ["First", "Second", "Third"]);

        let up = GymAct::MoveNote(third.clone(), None);
        assert_eq!(phone.act(up), Outcome::Done(()));
        let below = GymAct::MoveNote(first.clone(), Some(second.clone()));
        assert_eq!(phone.act(below), Outcome::Done(()));
        phone.gym = Phone::open(&phone.root);
        assert_eq!(phone.note_titles(), ["Third", "Second", "First"]);

        let delete = GymAct::DeleteNote(second.clone());
        assert_eq!(phone.act(delete.clone()), Outcome::Done(()));
        assert_eq!(phone.act(delete), Outcome::Done(()));
        assert_eq!(phone.note_titles(), ["Third", "First"]);

        let gone = Refused::Gone(RecordRef::Note(second.clone()));
        let below = GymAct::MoveNote(third, Some(second));
        assert_eq!(phone.act(below), Outcome::Refused(gone));
    }

    // A deletion that waits for its Undo, as another app of the account leaves one.
    #[derive(Clone)]
    struct HeldDeletion {
        type_name: &'static str,
        id: String,
    }

    impl WritingFunction for HeldDeletion {
        type Answer = ();

        fn run(self, desk: &mut WritingDesk<'_, '_>) -> Result<Drafted<()>, TurnError> {
            let delete = RecordWrite::delete(self.type_name, RecordId::named(&self.id));
            let gym = GymScope::new()?;
            let draft = Draft::new().with(delete).held();
            let gesture = draft.gesture(desk.store().registry(), gym.scope())?;
            Ok(Drafted::new((), Some(gesture)))
        }
    }

    #[test]
    fn a_note_stands_for_a_call_until_nobody_can_bring_it_back() {
        let phone = Phone::new("coach_held_note");
        let first = r#"{"id":"note-0001","title":"Big note","body":"First"}"#;
        let same = r#"{"id":"note-0002","title":"Big note","body":"First"}"#;

        let saved = phone.ask(GymAbility::SaveNote, first);
        let deletion = HeldDeletion {
            type_name: GymScope::NOTE,
            id: "note-0001".to_owned(),
        };
        phone.gym.store.write(phone.plan(), deletion).unwrap();

        assert_eq!(phone.ask(GymAbility::ListNotes, "{}"), r#"{"notes":[]}"#);
        assert_eq!(phone.ask(GymAbility::SaveNote, first), saved);
        assert_eq!(phone.ask(GymAbility::SaveNote, same), saved);

        let edit = r#"{"id":"note-0001","body":"Second"}"#;
        assert_eq!(phone.ask(GymAbility::EditNote, edit), "refused");
        let gone = r#"{"deleted":true,"noteId":"note-0001"}"#;
        assert_eq!(
            phone.ask(GymAbility::DeleteNote, r#"{"id":"note-0001"}"#),
            gone
        );
    }

    #[test]
    fn a_note_is_changed_in_its_place_and_deleted_for_good_though_each_is_asked_twice() {
        let mut phone = Phone::new("coach_changes_notes");
        let save = |id: &str, title: &str| {
            let note = format!(r#"{{"id":"{id}","title":"{title}","body":"Some words"}}"#);
            phone.ask(GymAbility::SaveNote, &note)
        };
        save("note-0001", "Big note");
        save("note-0002", "Small note");

        let edit = r#"{"id":"note-0001","body":" Other words "}"#;
        let edited = r#"{"body":"Other words","id":"note-0001","position":0,"title":"Big note"}"#;
        assert_eq!(phone.ask(GymAbility::EditNote, edit), edited);
        assert_eq!(phone.ask(GymAbility::EditNote, edit), edited);

        let delete = r#"{"id":"note-0002"}"#;
        let deleted = r#"{"deleted":true,"noteId":"note-0002"}"#;
        assert_eq!(phone.ask(GymAbility::DeleteNote, delete), deleted);
        assert_eq!(phone.ask(GymAbility::DeleteNote, delete), deleted);

        phone.gym = Phone::open(&phone.root);
        assert_eq!(
            phone.ask(GymAbility::ListNotes, "{}"),
            format!(r#"{{"notes":[{edited}]}}"#)
        );
    }

    #[test]
    fn a_set_nobody_can_read_stops_the_calls_that_read_the_log_and_no_other() {
        let phone = Phone::new("coach_unreadable");
        let id = phone.start(None);
        let unread = AddSets {
            workout: id,
            reps: 0,
        };
        phone.gym.store.write(phone.plan(), unread).unwrap();

        let unreadable = Unreadable::new(GymScope::SET, "reps").to_string();
        assert_eq!(phone.ask(GymAbility::GetStats, "{}"), unreadable);
        assert_eq!(phone.ask(GymAbility::ListNotes, "{}"), r#"{"notes":[]}"#);
    }

    #[test]
    #[ignore = "it measures, and only a release build tells anything"]
    fn the_time_a_gym_takes_after_a_year_of_three_hundred_workouts_is_told() {
        let mut phone = Phone::new("measured");
        let tables = ZoneTables::open(Path::new("/usr/share/zoneinfo")).unwrap();
        let berlin = tables.zone("Europe/Berlin").unwrap();
        let days = ["Small day", "Big day"].map(|name| phone.add_routine(name, 0));
        for round in 0..300 {
            phone.now += 29 * 3_600_000;
            let day = berlin.day(History::instant(EpochMillis::new(phone.now))).unwrap();
            let weigh_in = WeighInSave::new(day, 80.0, day).unwrap();
            assert_eq!(phone.act(GymAct::SaveWeighIn(weigh_in)), Outcome::Done(()));

            let past = phone.start(days.get(round % 3));
            let added = phone
                .gym
                .store
                .write(
                    phone.plan(),
                    AddSets {
                        workout: past.clone(),
                        reps: 5,
                    },
                )
                .unwrap();
            assert_eq!(Acted::new(added).outcome(), Outcome::Done(()));
            phone.now += 60_000;
            assert_eq!(
                phone.in_workout(&past, WorkoutAct::Finish),
                Outcome::Done(())
            );
        }

        let id = phone.start(None);
        for number in 1..=5 {
            phone.now += 60_000;
            let set = RackSet::typed(movement("back-squat"), number, HeldLoad::EMPTY_BAR, 5);
            let set = NewSet::new(set.unwrap());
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

        for _ in 0..5 {
            let started = Instant::now();
            let held = phone.held();
            let read = started.elapsed();
            let started = Instant::now();
            assert_eq!(held.shown().listed_routines().len(), 2);
            println!(
                "the gym read in {read:?}, its routines listed in {:?}",
                started.elapsed()
            );

            let logbook = held.shown().logbook().unwrap();
            let started = Instant::now();
            assert_eq!(logbook.last_sets().len(), 1);
            let last_sets = started.elapsed();
            let started = Instant::now();
            assert_eq!(logbook.trainings(days[0].id()).len(), 20);
            let trainings = started.elapsed();
            let started = Instant::now();
            assert!(phone.gym.store.read(ReadUnsent).unwrap().into_parts().0.is_ok());
            println!(
                "every last set in {last_sets:?}, a routine's history in {trainings:?}, what is unsent in {:?}",
                started.elapsed()
            );

            let zone = tables.zone("Europe/Berlin").unwrap();

            let started = Instant::now();
            let logbook = held.shown().logbook().unwrap();
            let catalogue = held.shown().program().catalogue();
            let history = History::new(logbook, catalogue, zone).unwrap();
            let opened = started.elapsed();

            let started = Instant::now();
            assert!(LogPage::new(&history, 1).has_older());
            let page = started.elapsed();

            let started = Instant::now();
            let squat = movement("back-squat");
            let record = MovementRecord::new(&history, &squat, ChartWindow::All);
            assert!(record.strength().is_some());
            let record = started.elapsed();

            let today = history.today();
            let weigh_in = WeighInSave::new(today, 81.0, today).unwrap();
            let started = Instant::now();
            assert_eq!(phone.act(GymAct::SaveWeighIn(weigh_in)), Outcome::Done(()));
            println!(
                "log {opened:?}, a page {page:?}, a record {record:?}, a weigh-in {:?}",
                started.elapsed()
            );
        }
    }
}

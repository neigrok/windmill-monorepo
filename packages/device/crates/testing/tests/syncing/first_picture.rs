use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::Arc;

use device_gym::acts::GymAct;
use device_gym::gym::Gym;
use device_gym::history::logbook::LogReach;
use device_gym::movement_edit::MovementEdit;
use device_gym::not_taken::acts::NotTakenAct;
use device_gym::own_rows::GymRows;
use device_gym::picture::{GymPicture, Reading};
use device_gym::records::{GymScope, HeldGym, StoredRecord};
use device_gym::routine_save::RoutineSave;
use device_gym::workout::acts::WorkoutAct;
use device_gym::workout::edit::WorkoutEdit;
use device_gym::workout::held_workout::HeldWorkout;
use device_gym::workout::log::HeldLog;
use device_gym::workout::open::{OpenWorkout, WorkoutMovement};
use device_gym::workout::rack_set::RackSet;
use device_gym::workout::sets::{NewSet, SetFix, SetValues};
use device_kit::acts::Outcome;
use device_kit::store::{DataPlace, ProductStore};
use device_kit::syncing::orders::Heard;
use device_testing::line::{Fate, Line};
use device_testing::phone::Phone;
use device_testing::service::{self, Service};
use product_gym::ids::{MovementId, WorkoutId};
use product_gym::plan::{PlanEntry, SetTarget, Targets};
use product_gym::routine::Routine;
use product_gym::time::EpochMillis;
use product_gym::values::{HeldLoad, Name, RestSeconds, TargetReps};
use product_gym::workout::NotedWorkout;
use sync_core::id::AccountId;
use sync_replica::instance::presence::Presence;
use sync_replica_sqlite::asked::AskedRequest;
use sync_replica_sqlite::errors::TurnError;
use sync_replica_sqlite::function::{LentStore, ReadingFunction, WritePlan};

use crate::pages::Folder;

// Choices that one seed makes, the same on every machine (SplitMix64).
struct Draws(u64);

impl Draws {
    fn below(&mut self, count: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mixed = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        let count = u64::try_from(count).unwrap();

        usize::try_from((mixed ^ (mixed >> 31)) % count).unwrap()
    }

    fn one<T: Clone>(&mut self, of: &[T]) -> Option<T> {
        match of.len() {
            0 => None,
            count => Some(of[self.below(count)].clone()),
        }
    }

    fn movement(&mut self) -> MovementId {
        let movements = [
            "back-squat",
            "bench-press",
            "barbell-row",
            "chin-up",
            "deadlift",
        ];
        MovementId::new(movements[self.below(movements.len())]).unwrap()
    }
}

// An act reads its own workout alone, or the open one. Each is held here to what the whole log says of it, for every workout there is, for one that is gone and for one that nobody has.
#[derive(Clone)]
struct CompareWorkouts {
    now: EpochMillis,
}

impl ReadingFunction for CompareWorkouts {
    // How many were compared.
    type Answer = usize;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<usize, TurnError> {
        let gym = HeldGym::read(store).unwrap();
        let log = HeldLog::shown(&gym, self.now).unwrap();
        assert_eq!(HeldWorkout::open(&gym, self.now).unwrap(), log.open());

        let names = gym.drawn().names(GymScope::WORKOUT);
        let ids = names.iter().map(|name| name.id().text().unwrap());
        for id in ids.chain(["w_nobodys".into()]) {
            let id = WorkoutId::new(&id).unwrap();
            let held = HeldWorkout::shown(&gym, &id, self.now).unwrap();
            assert_eq!(held, log.workout(&id));
        }

        let workouts = log.workouts();

        let sets = workouts.iter().flat_map(NotedWorkout::sets);
        for noted in sets {
            let id = noted.set().id();
            let named = gym.drawn().named(GymScope::SET, id.as_str(), StoredRecord::noted_set);
            assert_eq!(named.unwrap().alive(), log.drawn().find_set(id));
        }
        Ok(workouts.len())
    }
}

// One phone of the person: its store as the app drives it, and the gym beside it as its screens read and write it.
struct Handset {
    gym: Gym,
    phone: Phone,
    account: Option<&'static str>,
    started: BTreeSet<WorkoutId>,
    is_reached: bool,
    // Whether it holds a finish that no service has heard.
    has_unsent_finish: bool,
    _folder: Folder,
}

impl Handset {
    fn new(
        name: &str,
        account: Option<&'static str>,
        service: &Rc<dyn Service>,
        now: u64,
    ) -> Handset {
        let folder = Folder::new(&format!("first_picture_{name}"));
        let place = DataPlace::new(folder.path(), folder.path());
        let gym = Gym::new(&place, Presence::new(true)).unwrap();
        if let Some(account) = account {
            let sign_in = || AskedRequest::SignIn {
                account: AccountId::new(account).unwrap(),
                holds_records: Default::default(),
                answers: Default::default(),
                asks: false,
            };
            gym.store().change_account(sign_in).unwrap();
        }

        let registry = include_str!("../../../../../api-contract/gym/sync/gym.registry.json");
        let rows = Arc::new(GymRows);
        let store = ProductStore::new(&place, "gym", registry, Presence::new(true), rows);
        let mut phone = Phone::new(store.unwrap(), Line::new(service.clone()));
        phone.freeze(now);

        Handset {
            gym,
            phone,
            account,
            started: BTreeSet::new(),
            is_reached: true,
            has_unsent_finish: false,
            _folder: folder,
        }
    }

    fn reads(&self, reading: Reading) -> GymPicture {
        let now = EpochMillis::new(self.phone.moment().wall());
        let read = self.gym.picture(now, reading).unwrap();

        read.into_parts().0.unwrap().into_shown()
    }

    fn open(&self) -> Option<WorkoutId> {
        let gym = self.reads(Reading::Whole);

        gym.workout().unwrap().map(|open| open.id().clone())
    }

    // Whether it was done: what another phone has changed meanwhile may be refused.
    fn does(&mut self, act: GymAct) -> bool {
        let now = EpochMillis::new(self.phone.moment().wall());
        let binding = self.gym.picture(now, Reading::Whole).unwrap().into_parts().0.unwrap();
        let plan = WritePlan::new(binding.binding().cloned(), self.phone.moment());
        let outcome = self.gym.act(plan, act).unwrap().outcome();
        self.phone.hear(Heard::InFront);

        match outcome {
            Outcome::Done(()) => true,
            Outcome::Refused(_) => false,
            Outcome::NotTaken(_) | Outcome::Unreadable(_) => panic!("{outcome:?}"),
        }
    }

    fn in_workout(&mut self, workout: &WorkoutId, act: WorkoutAct) -> bool {
        self.does(GymAct::InWorkout(workout.clone(), act))
    }

    fn is_reached(&mut self, is_reached: bool) {
        self.is_reached = is_reached;
        self.has_unsent_finish &= !is_reached;
        let fate = match is_reached {
            true => Fate::Answered,
            false => Fate::Lost,
        };
        self.phone.line().lay_down(&[fate]);
        self.phone.line().lay_down_for_pulls(&[fate]);
        self.phone.hear(Heard::InFront);
    }

    // One thing that a person does to their gym.
    fn takes_a_step(&mut self, draws: &mut Draws) {
        let gym = self.reads(Reading::Whole);
        match gym.workout().unwrap() {
            Some(open) if draws.below(4) > 0 => self.trains(open, draws),
            Some(_) | None => self.keeps_the_program(&gym, draws),
        }
    }

    fn trains(&mut self, open: &OpenWorkout, draws: &mut Draws) {
        let sets = open.movements().iter().flat_map(WorkoutMovement::sets).cloned();
        let noted = draws.one(&sets.collect::<Vec<_>>());
        let waiting = open.movements().iter().map(WorkoutMovement::next_set);
        let waiting = draws.one(&waiting.collect::<Vec<_>>());

        let id = open.id().clone();
        match (draws.below(10), noted, waiting) {
            (0..=4, _, Some(set)) => {
                self.in_workout(&id, WorkoutAct::LogSet(NewSet::new(set)));
            }
            (0..=4, _, None) | (5, _, _) => {
                let movement = draws.movement();
                let shown = open.movements().iter().find(|shown| *shown.id() == movement);
                let number = shown.map_or(1, |shown| shown.next_set().number());
                let load = HeldLoad::new([20.0, 40.0, 60.0][draws.below(3)]).unwrap();
                let set = RackSet::typed(movement, number, load, 5).unwrap();
                self.in_workout(&id, WorkoutAct::LogSet(NewSet::new(set)));
            }
            (6, Some(noted), _) => {
                self.in_workout(&id, WorkoutAct::DeleteSet(noted.set().id().clone()));
            }
            (7, Some(noted), _) => {
                let left = SetValues::new(noted.set().load(), 8, noted.note()).unwrap();
                let set = noted.set().id().clone();
                let fix = SetFix::new(set, SetValues::from(&noted), left).unwrap();
                self.in_workout(&id, WorkoutAct::CorrectSet(fix));
            }
            (8, _, _) => {
                let edit = WorkoutEdit::Add(draws.movement());
                self.in_workout(&id, WorkoutAct::Edit { edit, made: None });
            }
            _ => {
                let act = match draws.below(8) {
                    0 => WorkoutAct::Discard,
                    _ => WorkoutAct::Finish,
                };
                let is_over = self.in_workout(&id, act);
                self.has_unsent_finish |= is_over && !self.is_reached;
            }
        }
    }

    fn keeps_the_program(&mut self, gym: &GymPicture, draws: &mut Draws) {
        let routines = gym.program().routines().all().to_vec();
        let not_taken = gym.not_taken().all().first();
        match (draws.below(12), draws.one(&routines)) {
            (0..=4, routine) => {
                let routine = routine.filter(|_| draws.below(4) > 0);
                // One that was begun by mistake is over at once, and the next begins in the same moment.
                if draws.below(4) == 0 && self.does(GymAct::StartWorkout(None)) {
                    let open = self.open().unwrap();
                    self.in_workout(&open, WorkoutAct::Finish);
                }
                if self.does(GymAct::StartWorkout(
                    routine.map(|routine| routine.id().clone()),
                )) {
                    let open = self.open().unwrap();
                    self.started.insert(open);
                }
            }
            (5, Some(routine)) => {
                self.does(GymAct::DeleteRoutine(routine.id().clone()));
            }
            (6 | 7, _) => {
                let movement = draws.movement();
                let catalogue = gym.program().catalogue();
                let opened = catalogue.find(&movement).unwrap().clone();
                let name = format!("Big movement {}", draws.below(100));
                let loading = opened.loading();
                let edit = MovementEdit::new(opened, &name, loading);
                self.does(GymAct::EditMovement(edit));
            }
            (8, _) => {
                let rest = RestSeconds::new([60, 90, 120][draws.below(3)]).unwrap();
                self.does(GymAct::SetRest(Some(rest)));
            }
            (9 | 10, _) if gym.refused().is_some() || not_taken.is_some() => {
                if let Some(refused) = gym.refused() {
                    self.does(GymAct::CloseRefused(refused.as_read().clone()));
                }
                if let Some(not_taken) = not_taken {
                    let id = not_taken.id().clone();
                    self.does(GymAct::ToNotTaken(id, NotTakenAct::Discard));
                }
            }
            (5, None) | (9.., _) => {
                let moment = self.phone.moment();
                let binding = self.gym.notes().unwrap().into_parts().0.unwrap();
                let plan = WritePlan::new(binding.binding().cloned(), moment);
                let id = self.gym.mint_routine_id(plan).unwrap();
                let movements = BTreeSet::from([draws.movement(), draws.movement()]);
                let reps = TargetReps::new(5).unwrap();
                let target = SetTarget::new(Some(reps), None);
                let lines = movements.into_iter().map(|movement| {
                    PlanEntry::new(movement, Targets::new(Some(vec![target; 2]), None))
                });
                let position = u32::try_from(routines.len()).unwrap();
                let routine = Routine::new(id, Name::new("Big day"), lines.collect());
                let routine = routine.with_position(position);
                self.does(GymAct::SaveRoutine(RoutineSave::new(None, routine, vec![])));
            }
        }
    }

    // Both readings say the same of all that the first one tells. What it met is counted, so that no kind of moment goes untried.
    fn compare_readings(&self, met: &mut BTreeMap<&'static str, usize>) {
        let first = self.reads(Reading::First);
        let whole = self.reads(Reading::Whole);
        let now = EpochMillis::new(self.phone.moment().wall());
        let compared = self.gym.store().read(CompareWorkouts { now }).unwrap().into_parts().0;
        assert_eq!(compared, whole.logbook().unwrap().workouts().len());

        assert_eq!(first.program(), whole.program());
        assert_eq!(first.workout(), whole.workout());
        assert_eq!(first.refused(), whole.refused());
        assert_eq!(first.not_taken(), whole.not_taken());
        assert_eq!(first.is_whole(), whole.is_whole());
        assert_eq!(whole.log_reach() == LogReach::Whole, whole.is_whole());
        assert_eq!(first.listed_routines(), whole.listed_routines());
        assert_eq!(first.routine_at_hand(), whole.routine_at_hand());

        let last_sets = whole.last_sets();
        let last_sets = last_sets.into_iter().filter(|last_set| {
            let open = first.workout().unwrap().into_iter().flat_map(OpenWorkout::movements);
            let mut asked = open.map(WorkoutMovement::id);
            asked.any(|movement| movement == last_set.movement())
        });
        let first_sets = first.last_sets();
        assert!(last_sets.collect::<Vec<_>>().iter().all(|last_set| first_sets.contains(last_set)));
        assert!(first_sets.iter().all(|last_set| whole.last_sets().contains(last_set)));

        if first.log_reach() != LogReach::NotReadYet {
            assert_eq!(first, whole);
            let is_refused = whole.refused().is_some() || !whole.not_taken().all().is_empty();
            *met.entry("a refusal held").or_default() += usize::from(is_refused);
            return;
        }
        assert_eq!(first.logbook(), None);

        let log = whole.logbook().unwrap().workouts();
        let starts: BTreeSet<EpochMillis> =
            log.iter().map(|noted| noted.workout().started_at()).collect();
        let over = log.iter().filter(|noted| !noted.workout().is_open());
        let newest = over.max_by(|left, right| left.workout().compare_start(right.workout()));
        let newest = newest.map(NotedWorkout::id);
        let open = whole.workout().unwrap();
        let movements = open.map(OpenWorkout::movements).unwrap_or_default();
        let last_times = movements.iter().filter_map(WorkoutMovement::last_time);
        let mut last_times = last_times.map(|last_time| last_time.workout().id());
        let mut names = movements.iter().filter_map(WorkoutMovement::movement);
        let kinds = [
            ("the part alone", true),
            ("nobody signed in", self.account.is_none()),
            ("still coming", !whole.is_whole()),
            (
                "a last time",
                movements.iter().any(|shown| shown.last_time().is_some()),
            ),
            (
                "an older last time",
                last_times.any(|last_time| Some(last_time) != newest),
            ),
            (
                "open elsewhere",
                open.is_some_and(|open| !self.started.contains(open.id())),
            ),
            ("an unsent finish", self.has_unsent_finish),
            ("one start for two", starts.len() < log.len()),
            (
                "a renamed movement",
                names.any(|movement| movement.name().as_str().starts_with("Big movement")),
            ),
        ];
        for (kind, is_met) in kinds {
            *met.entry(kind).or_default() += usize::from(is_met);
        }
    }
}

#[test]
fn the_first_picture_says_nothing_that_the_whole_denies() {
    let mut met = BTreeMap::new();
    for seed in 0..12 {
        let mut draws = Draws(seed);
        let service: Rc<dyn Service> = Rc::from(service::gym());
        // Two phones of an account, and one that nobody has signed in on, whose whole gym waits in its queue.
        let accounts = [
            ("one", Some("John Doe")),
            ("other", Some("John Doe")),
            ("nobodys", None),
        ];
        let mut handsets = accounts.map(|(name, account)| Handset::new(name, account, &service, 0));

        for step in 0..60 {
            let place = draws.below(3);
            let account = handsets[place].account;
            match draws.below(12) {
                0 => handsets[place].is_reached(false),
                1 | 2 => handsets.iter_mut().for_each(|handset| handset.is_reached(true)),
                // Another phone takes its place, and reads all of it from the account.
                3 if step % 10 == 9 && account.is_some() => {
                    let now = handsets[place].phone.moment().mono();
                    let name = format!("new_{step}");
                    handsets[place] = Handset::new(&name, account, &service, now);
                    handsets[place].phone.hear(Heard::InFront);
                }
                _ => handsets[place].takes_a_step(&mut draws),
            }
            handsets[place].compare_readings(&mut met);

            // Nothing goes by between two acts of one moment.
            let goes_by = [0, 0, 150, 3_000, 60_000, 60_000, 60_000][draws.below(7)];
            // And a workout left for five hours, with the phones asleep, has closed by itself.
            let is_left = draws.below(8) == 0;
            for handset in &mut handsets {
                handset.phone.run(goes_by);
                if is_left {
                    handset.phone.freeze(18_000_000);
                    handset.phone.hear(Heard::InFront);
                }
                handset.compare_readings(&mut met);
            }
        }
    }

    assert_eq!(met.len(), 10);
    assert!(met.values().all(|count| *count > 0), "{met:?}");
}

#[test]
fn a_movement_that_was_last_lifted_long_ago_is_told_by_the_whole() {
    let service: Rc<dyn Service> = Rc::from(service::gym());
    let mut handset = Handset::new("long_ago", Some("John Doe"), &service, 0);
    handset.phone.hear(Heard::InFront);
    handset.phone.run(3_000);

    let lifts = |handset: &mut Handset, movement: &str| {
        let movement = MovementId::new(movement).unwrap();
        let set = RackSet::typed(movement, 1, HeldLoad::new(80.0).unwrap(), 5).unwrap();
        let open = handset.open().unwrap();
        assert!(handset.in_workout(&open, WorkoutAct::LogSet(NewSet::new(set))));
    };
    let trains = |handset: &mut Handset, movement: &str| {
        assert!(handset.does(GymAct::StartWorkout(None)));
        lifts(handset, movement);
        let open = handset.open().unwrap();
        assert!(handset.in_workout(&open, WorkoutAct::Finish));
        handset.phone.run(60_000);
    };
    trains(&mut handset, "deadlift");
    trains(&mut handset, "bench-press");
    (0..29).for_each(|_| trains(&mut handset, "back-squat"));
    assert!(handset.does(GymAct::StartWorkout(None)));

    let told = |handset: &Handset| {
        let first = handset.reads(Reading::First);
        let open = first.workout().unwrap().unwrap();
        let last_times = open.movements().iter().map(|shown| shown.last_time().is_some());
        (first.log_reach(), last_times.collect::<Vec<_>>())
    };
    lifts(&mut handset, "bench-press");
    assert_eq!(told(&handset), (LogReach::NotReadYet, vec![true]));
    lifts(&mut handset, "deadlift");
    assert_eq!(told(&handset), (LogReach::Whole, vec![true, true]));
}

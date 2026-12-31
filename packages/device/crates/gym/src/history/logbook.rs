use std::collections::BTreeMap;
use std::sync::Arc;

use product_gym::body::WeighIn;
use product_gym::ids::{MovementId, RoutineId};
use product_gym::movement::Movement;
use product_gym::reads::last_time::LastSet;
use product_gym::reads::program::LastTrainings;
use product_gym::time::EpochMillis;
use product_gym::workout::{LoggedWorkout, NotedWorkout, Workout};

use crate::catalogue::Catalogue;
use crate::errors::Unreadable;
use crate::history::weigh_ins::WeighIns;
use crate::records::GymView;

// How much of the log a picture of the gym is told by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogReach {
    // The phone may hold more of it than was read.
    NotReadYet,
    // More is still to come from the account, or a record of it is one that nobody can read.
    NotWhole,
    Whole,
}

// Every workout and every weigh-in that one reading of the gym found. Nothing is worked out of them until a screen asks, so a set is logged as fast beside a long log as beside a short one.
#[derive(Clone, Debug, PartialEq)]
pub struct Logbook {
    workouts: Arc<[NotedWorkout]>,
    weigh_ins: Vec<WeighIn>,
    now: EpochMillis,
    // Whether the phone holds all that was ever logged.
    is_whole: bool,
}

impl Logbook {
    const FOREMOST_COUNT: usize = 6;
    const RECENT_WORKOUT_COUNT: usize = 50;
    const TRAINING_COUNT: usize = 20;
    // The movements most programs begin with, for one that has no log to tell by.
    const OPENERS: [&'static str; 6] = [
        "back-squat",
        "bench-press",
        "deadlift",
        "overhead-press",
        "barbell-row",
        "chin-up",
    ];

    pub fn new(
        workouts: Arc<[NotedWorkout]>,
        weigh_ins: WeighIns,
        now: EpochMillis,
        is_whole: bool,
    ) -> Logbook {
        Logbook {
            workouts,
            weigh_ins: weigh_ins.into_all(),
            now,
            is_whole,
        }
    }

    pub fn shown(
        view: &GymView,
        workouts: Arc<[NotedWorkout]>,
        now: EpochMillis,
        is_whole: bool,
    ) -> Result<Logbook, Unreadable> {
        Ok(Logbook::new(
            workouts,
            WeighIns::shown(view)?,
            now,
            is_whole,
        ))
    }

    // The one a person is in among them.
    pub fn workouts(&self) -> &[NotedWorkout] {
        &self.workouts
    }

    pub fn weigh_ins(&self) -> &[WeighIn] {
        &self.weigh_ins
    }

    // The moment it was read at.
    pub fn now(&self) -> EpochMillis {
        self.now
    }

    pub fn is_whole(&self) -> bool {
        self.is_whole
    }

    pub fn last_trainings(&self) -> LastTrainings {
        let workouts: Vec<&Workout> = self.workouts.iter().map(NotedWorkout::workout).collect();

        Logbook::latest_trainings(&workouts)
    }

    // By the workouts that are finished, for the one a person is in is no training yet, and by the link of the history, as a routine's own history is listed.
    pub fn latest_trainings(workouts: &[&Workout]) -> LastTrainings {
        let finished = workouts.iter().filter(|workout| !workout.is_open());
        let trainings: Vec<(&RoutineId, EpochMillis)> = finished
            .filter_map(|workout| Some((workout.history_routine()?, workout.started_at())))
            .collect();

        LastTrainings::new(&trainings)
    }

    // The last set of each movement that was ever lifted. None until all of the log is here, for each workout that comes in could hold a later one.
    pub fn last_sets(&self) -> Vec<LastSet> {
        if !self.is_whole {
            return Vec::new();
        }

        let workouts: Vec<LoggedWorkout> = self.workouts.iter().map(NotedWorkout::logged).collect();
        LastSet::all(&workouts)
    }

    // The latest workouts of a routine that are finished, the newest first, by the link its last training is told by. None until all of the log is here.
    pub fn trainings(&self, routine: &RoutineId) -> Vec<&NotedWorkout> {
        if !self.is_whole {
            return Vec::new();
        }

        let mut trainings = self.finished_newest_first();
        trainings.retain(|noted| noted.workout().history_routine() == Some(routine));
        trainings.truncate(Logbook::TRAINING_COUNT);
        trainings
    }

    fn finished_newest_first(&self) -> Vec<&NotedWorkout> {
        let finished = self.workouts.iter().filter(|noted| !noted.workout().is_open());
        let mut newest_first: Vec<&NotedWorkout> = finished.collect();
        newest_first.sort_by(|left, right| right.workout().compare_start(left.workout()));
        newest_first
    }

    // The movements a person most likely looks for: those trained in the most of the latest workouts, then the openers.
    pub fn foremost<'c>(&self, catalogue: &'c Catalogue) -> Vec<&'c Movement> {
        let mut workout_counts: BTreeMap<&MovementId, usize> = BTreeMap::new();
        for noted in self.finished_newest_first().into_iter().take(Logbook::RECENT_WORKOUT_COUNT) {
            let mut counted: Vec<&MovementId> = Vec::new();
            for noted_set in noted.sets() {
                let movement = noted_set.set().movement();
                if !counted.contains(&movement) {
                    counted.push(movement);
                    *workout_counts.entry(movement).or_default() += 1;
                }
            }
        }

        let trained = catalogue.movements().iter();
        let mut trained: Vec<(&Movement, usize)> = trained
            .filter_map(|movement| Some((movement, *workout_counts.get(movement.id())?)))
            .collect();
        trained.sort_by_key(|(_, workout_count)| std::cmp::Reverse(*workout_count));

        let mut foremost: Vec<&Movement> =
            trained.into_iter().map(|(movement, _)| movement).collect();
        for opener in Logbook::OPENERS {
            let mut movements = catalogue.movements().iter();
            let found = movements.find(|movement| movement.id().as_str() == opener);
            foremost.extend(found.filter(|movement| !foremost.contains(movement)));
        }
        foremost.truncate(Logbook::FOREMOST_COUNT);
        foremost
    }
}

#[cfg(test)]
mod tests {
    use product_gym::ids::WorkoutId;
    use product_gym::workout::Finish;

    use super::*;
    use crate::history::samples::SampleLog;

    // An imported workout has the link of the history alone.
    #[test]
    fn a_routine_was_last_trained_by_its_finished_workouts_whichever_way_they_were_linked() {
        let routine = |id: &str| RoutineId::new(id).unwrap();
        let workout =
            |id: &str, at: u64| Workout::new(WorkoutId::new(id).unwrap(), EpochMillis::new(at));
        let finish = || Finish::new(EpochMillis::new(9_000), None);
        let started = workout("workout1", 1_000)
            .with_routine(Some(routine("routine1")), Some(routine("routine1")))
            .with_finish(finish());
        let imported = workout("workout2", 2_000)
            .with_routine(None, Some(routine("routine1")))
            .with_finish(finish());
        let open = workout("workout3", 3_000)
            .with_routine(Some(routine("routine2")), Some(routine("routine2")));
        let workouts = [started, imported, open].map(|workout| NotedWorkout::new(workout, vec![]));
        let now = EpochMillis::new(10_000);
        let logbook = Logbook::new(Arc::new(workouts), WeighIns::new(vec![]), now, true);

        let imported_at = EpochMillis::new(2_000);
        assert_eq!(
            logbook.last_trainings(),
            LastTrainings::new(&[(&routine("routine1"), imported_at)])
        );
    }

    #[test]
    fn a_movement_s_last_set_is_the_end_of_its_newest_workout_and_untold_until_the_log_is_whole() {
        let ramp = [
            ("back-squat", 60.0, 5),
            ("dip", 0.0, 8),
            ("back-squat", 100.0, 3),
        ];
        let log = SampleLog::new().with_workout("2027-01-05T18:00:00Z", 60, &ramp).with_workout(
            "2027-01-01T18:00:00Z",
            60,
            &[("back-squat", 120.0, 1)],
        );

        let last_sets = log.logbook("2027-01-15T18:00:00Z").last_sets();
        let told: Vec<_> = last_sets
            .iter()
            .map(|last| {
                (
                    last.movement().as_str(),
                    last.load().kg(),
                    last.reps().count(),
                    last.at(),
                )
            })
            .collect();
        let began_at = SampleLog::at("2027-01-05T18:00:00Z");
        assert_eq!(
            told,
            [
                ("back-squat", 100.0, 3, began_at),
                ("dip", 0.0, 8, began_at)
            ]
        );

        let cut_short = log.cut_short().logbook("2027-01-15T18:00:00Z");
        assert_eq!(cut_short.last_sets(), []);
    }

    #[test]
    fn a_routine_s_history_is_its_latest_finished_workouts_and_untold_until_the_log_is_whole() {
        let big_day = RoutineId::new("routine1").unwrap();
        let small_day = RoutineId::new("routine2").unwrap();
        let began = |id: &str, at: u64, routine: &RoutineId| {
            Workout::new(WorkoutId::new(id).unwrap(), EpochMillis::new(at))
                .with_routine(None, Some(routine.clone()))
        };
        let finish = || Finish::new(EpochMillis::new(90_000), None);
        let finished = (1..=21).map(|at| {
            began(&format!("workout{at:02}"), at * 1_000, &big_day).with_finish(finish())
        });
        let others = [
            began("workout50", 50_000, &small_day).with_finish(finish()),
            began("workout60", 60_000, &big_day),
        ];
        let workouts = finished.chain(others).map(|workout| NotedWorkout::new(workout, vec![]));
        let workouts: Arc<[NotedWorkout]> = workouts.collect();
        let logbook = |is_whole: bool| {
            let now = EpochMillis::new(100_000);
            Logbook::new(workouts.clone(), WeighIns::new(vec![]), now, is_whole)
        };
        let told = |logbook: &Logbook| -> Vec<String> {
            let trainings = logbook.trainings(&big_day).into_iter();
            trainings.map(|noted| noted.id().as_str().to_owned()).collect()
        };

        let newest_twenty: Vec<String> =
            (2..=21).rev().map(|at| format!("workout{at:02}")).collect();
        assert_eq!(told(&logbook(true)), newest_twenty);
        assert_eq!(told(&logbook(false)), [""; 0]);
    }

    #[test]
    fn the_foremost_movements_are_the_most_trained_of_the_latest_workouts_and_then_the_openers() {
        let squat = [("back-squat", 100.0, 5)];
        let dips = [("dip", 0.0, 8), ("dip", 0.0, 8), ("chin-up", 0.0, 8)];
        let foremost = |log: &SampleLog| -> Vec<String> {
            let catalogue = SampleLog::catalogue();
            let found = log.logbook("2027-01-15T18:00:00Z").foremost(&catalogue);
            found.iter().map(|movement| movement.id().as_str().to_owned()).collect()
        };

        let openers = SampleLog::new();
        assert_eq!(
            foremost(&openers),
            [
                "back-squat",
                "bench-press",
                "deadlift",
                "overhead-press",
                "barbell-row",
                "chin-up"
            ]
        );

        let trained = SampleLog::new()
            .with_workout("2027-01-01T18:00:00Z", 60, &squat)
            .with_workout("2027-01-03T18:00:00Z", 60, &dips)
            .with_workout("2027-01-05T18:00:00Z", 60, &dips);
        let expected = [
            "chin-up",
            "dip",
            "back-squat",
            "bench-press",
            "deadlift",
            "overhead-press",
        ];
        assert_eq!(foremost(&trained), expected);

        let fifty_later = (0..50).fold(trained, |log, day| {
            let at = format!("2027-02-{:02}T{:02}:00:00Z", day / 2 + 1, day % 2 * 10);
            log.with_workout(&at, 10, &squat)
        });
        assert_eq!(foremost(&fifty_later)[..2], ["back-squat", "bench-press"]);
    }
}

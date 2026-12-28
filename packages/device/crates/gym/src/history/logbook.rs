use std::collections::BTreeMap;
use std::sync::Arc;

use product_gym::body::WeighIn;
use product_gym::ids::MovementId;
use product_gym::movement::Movement;
use product_gym::routine::Routine;
use product_gym::time::EpochMillis;
use product_gym::workout::NotedWorkout;

use crate::catalogue::Catalogue;
use crate::errors::Unreadable;
use crate::history::weigh_ins::WeighIns;
use crate::records::GymView;
use crate::routines::Routines;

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

    // The routine a person trained last, of those they still have.
    pub fn last_trained<'r>(&self, routines: &'r Routines) -> Option<&'r Routine> {
        let trained = self.workouts.iter().filter_map(|noted| {
            let routine = routines.find(noted.workout().routine()?)?;
            Some((noted.workout(), routine))
        });
        let last = trained.max_by(|(left, _), (right, _)| left.compare_start(right));

        last.map(|(_, routine)| routine)
    }

    // The movements a person most likely looks for: those trained in the most of the latest workouts, then the openers.
    pub fn foremost<'c>(&self, catalogue: &'c Catalogue) -> Vec<&'c Movement> {
        let finished = self.workouts.iter().filter(|noted| !noted.workout().is_open());
        let mut newest_first: Vec<&NotedWorkout> = finished.collect();
        newest_first.sort_by(|left, right| right.workout().compare_start(left.workout()));

        let mut workout_counts: BTreeMap<&MovementId, usize> = BTreeMap::new();
        for noted in newest_first.into_iter().take(Logbook::RECENT_WORKOUT_COUNT) {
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
    use crate::history::samples::SampleLog;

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

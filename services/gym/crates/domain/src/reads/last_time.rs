use std::collections::BTreeMap;

use crate::ids::MovementId;
use crate::time::EpochMillis;
use crate::values::{HeldLoad, Reps};
use crate::workout::{LoggedSet, LoggedWorkout, Workout};

// The newest finished workout that holds a movement, and its sets of it in the order they were done.
#[derive(Clone, Debug, PartialEq)]
pub struct LastTime {
    workout: Workout,
    sets: Vec<LoggedSet>,
}

impl LastTime {
    pub fn new(movement: &MovementId, workouts: &[LoggedWorkout]) -> Option<LastTime> {
        let newest = workouts
            .iter()
            .filter(|workout| !workout.workout().is_open() && workout.has_logged(movement))
            .max_by_key(|workout| (workout.workout().started_at(), workout.id()))?;

        Some(LastTime {
            workout: newest.workout().clone(),
            sets: newest.movement_sets(movement).into_iter().cloned().collect(),
        })
    }

    pub fn workout(&self) -> &Workout {
        &self.workout
    }

    pub fn sets(&self) -> &[LoggedSet] {
        &self.sets
    }
}

// The last set of a movement anyone logged, dated by its workout's start.
#[derive(Clone, Debug, PartialEq)]
pub struct LastSet {
    movement: MovementId,
    load: HeldLoad,
    reps: Reps,
    at: EpochMillis,
}

impl LastSet {
    // One a movement, in the order of their ids.
    pub fn all(workouts: &[LoggedWorkout]) -> Vec<LastSet> {
        let mut oldest_first: Vec<&LoggedWorkout> =
            workouts.iter().filter(|workout| !workout.workout().is_open()).collect();
        oldest_first.sort_by_key(|workout| (workout.workout().started_at(), workout.id()));

        let mut last_sets: BTreeMap<&MovementId, LastSet> = BTreeMap::new();
        for workout in oldest_first {
            for set in workout.sets() {
                let last_set = LastSet {
                    movement: set.movement().clone(),
                    load: set.load(),
                    reps: set.reps(),
                    at: workout.workout().started_at(),
                };
                last_sets.insert(set.movement(), last_set);
            }
        }
        last_sets.into_values().collect()
    }

    pub fn movement(&self) -> &MovementId {
        &self.movement
    }

    pub fn load(&self) -> HeldLoad {
        self.load
    }

    pub fn reps(&self) -> Reps {
        self.reps
    }

    pub fn at(&self) -> EpochMillis {
        self.at
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::{SetId, WorkoutId};
    use crate::workout::{ClosedBy, Finish};

    // A workout of two squats, its loads one kilogram apart.
    fn squats(id: &str, at: EpochMillis, kg: f64, is_open: bool) -> LoggedWorkout {
        let id = WorkoutId::new(id).unwrap();
        let set = |place: u64| {
            LoggedSet::new(
                SetId::new(&format!("{}-set-{place}", id.as_str())).unwrap(),
                id.clone(),
                MovementId::new("squat").unwrap(),
                HeldLoad::new(kg + place as f64).unwrap(),
                Reps::new(5).unwrap(),
                EpochMillis::new(at.millis() + place),
            )
        };

        let sets = vec![set(0), set(1)];
        let workout = Workout::new(id.clone(), at);
        if is_open {
            return LoggedWorkout::new(workout, sets);
        }
        LoggedWorkout::new(
            workout.with_finish(Finish::new(at, Some(ClosedBy::Finish))),
            sets,
        )
    }

    #[test]
    fn the_last_time_is_the_newest_finished_workout_the_higher_id_of_two_that_began_together() {
        let at = EpochMillis::new(1_800_000_000_000);
        let later = EpochMillis::new(1_800_086_400_000);
        let earlier = EpochMillis::new(1_799_913_600_000);
        let squat = MovementId::new("squat").unwrap();
        let workouts = [
            squats("workout-3", at, 100.0, false),
            squats("workout-2", at, 90.0, false),
            squats("workout-4", later, 120.0, true),
            squats("workout-9", earlier, 80.0, false),
        ];

        let last_time = LastTime::new(&squat, &workouts).unwrap();
        assert_eq!(last_time.workout().id().as_str(), "workout-3");

        let loads: Vec<f64> = last_time.sets().iter().map(|set| set.load().kg()).collect();
        assert_eq!(loads, [100.0, 101.0]);

        let last_sets = LastSet::all(&workouts);
        let read: Vec<(&str, f64, EpochMillis)> = last_sets
            .iter()
            .map(|last| (last.movement().as_str(), last.load().kg(), last.at()))
            .collect();
        assert_eq!(read, [("squat", 101.0, at)]);
    }
}

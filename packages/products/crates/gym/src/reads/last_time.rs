use std::collections::BTreeMap;

use crate::ids::MovementId;
use crate::time::EpochMillis;
use crate::values::{HeldLoad, Reps};
use crate::workout::{LoggedWorkout, NotedSet, NotedWorkout, Workout};

// The newest finished workout that holds a movement, and its sets of it in the order they were done.
#[derive(Clone, Debug, PartialEq)]
pub struct LastTime {
    workout: Workout,
    sets: Vec<NotedSet>,
}

impl LastTime {
    pub fn new(movement: &MovementId, workouts: &[NotedWorkout]) -> Option<LastTime> {
        let (workout, sets) = workouts
            .iter()
            .map(|noted| (noted.workout(), noted.movement_sets(movement)))
            .filter(|(workout, sets)| !workout.is_open() && !sets.is_empty())
            .max_by_key(|(workout, _)| (workout.started_at(), workout.id()))?;

        Some(LastTime {
            workout: workout.clone(),
            sets: sets.into_iter().cloned().collect(),
        })
    }

    pub fn workout(&self) -> &Workout {
        &self.workout
    }

    pub fn sets(&self) -> &[NotedSet] {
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
        order::sort_by_key(&mut oldest_first, |workout| {
            (workout.workout().started_at(), workout.id())
        });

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
    use crate::workout::{ClosedBy, Finish, LoggedSet};

    // A workout of two squats, its loads one kilogram apart.
    fn squats(id: &str, at: EpochMillis, kg: f64, is_open: bool) -> NotedWorkout {
        let id = WorkoutId::new(id).unwrap();
        let set = |place: u64| {
            let set = LoggedSet::new(
                SetId::new(&format!("{}-set-{place}", id.as_str())).unwrap(),
                id.clone(),
                MovementId::new("squat").unwrap(),
                HeldLoad::new(kg + place as f64).unwrap(),
                Reps::new(5).unwrap(),
                EpochMillis::new(at.millis() + place),
            );
            NotedSet::new(set, format!("Set {place}"))
        };

        let sets = vec![set(0), set(1)];
        let workout = Workout::new(id.clone(), at);
        if is_open {
            return NotedWorkout::new(workout, sets);
        }
        NotedWorkout::new(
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

        let sets: Vec<(f64, &str)> =
            last_time.sets().iter().map(|noted| (noted.set().load().kg(), noted.note())).collect();
        assert_eq!(sets, [(100.0, "Set 0"), (101.0, "Set 1")]);

        let last_sets = LastSet::all(&workouts.each_ref().map(|noted| noted.logged()));
        let read: Vec<(&str, f64, EpochMillis)> = last_sets
            .iter()
            .map(|last| (last.movement().as_str(), last.load().kg(), last.at()))
            .collect();
        assert_eq!(read, [("squat", 101.0, at)]);
    }
}

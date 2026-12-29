use product_gym::ids::{MovementId, SetId};
use product_gym::time::EpochMillis;
use product_gym::workout::{ClosedBy, Finish, LoggedSet, NotedSet, NotedWorkout, Workout};

use crate::catalogue::Catalogue;
use crate::errors::Refused;
use crate::not_taken::workouts::{NotTakenWorkout, Place};
use crate::workout::sets::SetValues;

// A set as a person left it. Its movement may be another one than it was lifted under.
#[derive(Clone, Debug, PartialEq)]
pub struct FixedSet {
    id: SetId,
    movement: MovementId,
    values: SetValues,
    completed_at: EpochMillis,
}

impl FixedSet {
    pub fn new(
        id: SetId,
        movement: MovementId,
        values: SetValues,
        completed_at: EpochMillis,
    ) -> Result<FixedSet, Refused> {
        values.refuse_note()?;

        Ok(FixedSet {
            id,
            movement,
            values,
            completed_at,
        })
    }
}

// A workout that was not taken, as a person left its form. A set the form leaves out is given up.
#[derive(Clone, Debug, PartialEq)]
pub struct WorkoutFix {
    started_at: EpochMillis,
    finished_at: EpochMillis,
    keeps_routine: bool,
    sets: Vec<FixedSet>,
}

impl WorkoutFix {
    pub fn new(
        started_at: EpochMillis,
        finished_at: EpochMillis,
        sets: Vec<FixedSet>,
    ) -> WorkoutFix {
        WorkoutFix {
            started_at,
            finished_at,
            keeps_routine: true,
            sets,
        }
    }

    pub fn without_routine(self) -> WorkoutFix {
        WorkoutFix {
            keeps_routine: false,
            ..self
        }
    }

    // The workout as it would be sent. The times and the routine of one that is there are the log's. A load that is left alone is not judged again.
    pub fn applied_to(
        &self,
        not_taken: &NotTakenWorkout,
        catalogue: &Catalogue,
    ) -> Result<NotTakenWorkout, Refused> {
        let mut sets = Vec::new();
        for noted in not_taken.held().sets() {
            let set = noted.set();
            let Some(fixed) = self.sets.iter().find(|fixed| fixed.id == *set.id()) else {
                continue;
            };

            let load = fixed.values.load().in_cents();
            if load != set.load() || fixed.movement != *set.movement() {
                catalogue.refuse_load(&fixed.movement, load)?;
            }
            let left = LoggedSet::new(
                set.id().clone(),
                set.workout().clone(),
                fixed.movement.clone(),
                load,
                fixed.values.reps(),
                fixed.completed_at,
            );
            sets.push(NotedSet::new(left, fixed.values.note().to_owned()));
        }

        let workout = not_taken.held().workout().clone();
        let workout = match not_taken.place() {
            Place::Missed(_) => workout,
            Place::Own(_) | Place::Apart => self.with_times(workout),
        };
        let held = NotedWorkout::new(workout, sets);
        Ok(not_taken.clone().with_held(held))
    }

    fn with_times(&self, workout: Workout) -> Workout {
        let finish = Finish::new(self.finished_at, Some(ClosedBy::Finish));
        let fixed = Workout::new(workout.id().clone(), self.started_at).with_finish(finish);
        if !self.keeps_routine {
            return fixed;
        }

        let fixed = fixed.with_routine(
            workout.routine().cloned(),
            workout.history_routine().cloned(),
        );
        match workout.plan() {
            Some(plan) => fixed.with_plan(plan.clone()),
            None => fixed,
        }
    }
}

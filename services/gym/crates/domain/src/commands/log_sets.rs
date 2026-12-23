use std::collections::BTreeSet;

use crate::errors::{RecordRef, Refusal};
use crate::ids::{SetId, WorkoutId};
use crate::intent::{Maker, Named};
use crate::movement::Movements;
use crate::rules::sets::{log_set, refuse_entered_set};
use crate::time::EpochMillis;
use crate::workout::{LoggedSet, LoggedWorkout};

// What stands under a set's id: its record, and whether the set first logged there was this one.
#[derive(Clone, Debug, PartialEq)]
pub struct SetClaim {
    held: Named<LoggedSet>,
    is_same_set: Option<bool>,
}

impl SetClaim {
    pub fn new(held: Named<LoggedSet>, is_same_set: Option<bool>) -> SetClaim {
        SetClaim { held, is_same_set }
    }

    // What became of the set an import brought, when the import is sent again.
    pub fn status(&self) -> SetStatus {
        match self.held {
            Named::Alive(_) => SetStatus::Replayed,
            Named::Unknown | Named::Foreign | Named::Dead => SetStatus::Deleted,
        }
    }

    // An id a set was ever logged under is spent, whatever became of it.
    pub fn refuse_spent(&self, id: &SetId) -> Result<(), Refusal> {
        match (&self.held, self.is_same_set) {
            (Named::Unknown, None) => Ok(()),
            (Named::Dead, _) | (Named::Unknown, Some(_)) => {
                Err(Refusal::RecordDead(RecordRef::Set(id.clone())))
            }
            (Named::Alive(_) | Named::Foreign, _) => {
                Err(Refusal::IdTaken(RecordRef::Set(id.clone())))
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetStatus {
    Created,
    Replayed,
    Deleted,
}

impl SetStatus {
    pub fn name(self) -> &'static str {
        match self {
            SetStatus::Created => "created",
            SetStatus::Replayed => "replayed",
            SetStatus::Deleted => "deleted",
        }
    }
}

// What became of a batch of sets, in the order they were sent, and whether their workout is gone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoggedBatch {
    statuses: Vec<SetStatus>,
    is_workout_deleted: bool,
}

impl LoggedBatch {
    pub fn new<W>(statuses: Vec<SetStatus>, workout: &Named<W>) -> LoggedBatch {
        LoggedBatch {
            statuses,
            is_workout_deleted: matches!(workout, Named::Dead),
        }
    }

    pub fn statuses(&self) -> &[SetStatus] {
        &self.statuses
    }

    pub fn is_workout_deleted(&self) -> bool {
        self.is_workout_deleted
    }

    // Whether the batch was logged before, so this one wrote nothing.
    pub fn is_replayed(&self) -> bool {
        !self.statuses.contains(&SetStatus::Created)
    }
}

// Sets an agent logs into one workout, all of them or none.
#[derive(Clone, Debug, PartialEq)]
pub struct LogSets {
    workout: WorkoutId,
    sets: Vec<LoggedSet>,
}

impl LogSets {
    // The most one call logs.
    pub const MOST: usize = 200;

    pub fn new(workout: WorkoutId, sets: Vec<LoggedSet>) -> LogSets {
        LogSets { workout, sets }
    }

    pub fn workout(&self) -> &WorkoutId {
        &self.workout
    }

    pub fn sets(&self) -> &[LoggedSet] {
        &self.sets
    }

    // What becomes of each set, in the order sent. `claims` are in that order too.
    pub fn run(
        &self,
        workout: &Named<LoggedWorkout>,
        claims: &[SetClaim],
        movements: &Movements,
        now: EpochMillis,
    ) -> Result<Vec<SetStatus>, Refusal> {
        LogSets::refuse_repeated(&self.sets)?;

        let mut statuses = Vec::with_capacity(self.sets.len());
        for (set, claim) in self.sets.iter().zip(claims) {
            let status = match (&claim.held, claim.is_same_set) {
                (Named::Unknown, None) => SetStatus::Created,
                (Named::Alive(held), Some(true)) if held.workout() == &self.workout => {
                    SetStatus::Replayed
                }
                (Named::Unknown | Named::Dead, Some(true)) => SetStatus::Deleted,
                (Named::Dead, None) => {
                    return Err(Refusal::RecordDead(RecordRef::Set(set.id().clone())));
                }
                (Named::Alive(_), Some(true))
                | (Named::Alive(_) | Named::Foreign, None)
                | (Named::Foreign, Some(true))
                | (_, Some(false)) => {
                    return Err(Refusal::IdTaken(RecordRef::Set(set.id().clone())));
                }
            };
            statuses.push(status);
        }
        if !statuses.contains(&SetStatus::Created) {
            return Ok(statuses);
        }

        let workout = workout.standing(RecordRef::Workout(self.workout.clone()))?;
        for (set, status) in self.sets.iter().zip(&statuses) {
            if *status == SetStatus::Created {
                LogSets::refuse_set(set, workout, movements, now).map_err(|because| {
                    Refusal::SetRefused {
                        set: set.id().clone(),
                        because: Box::new(because),
                    }
                })?;
            }
        }
        Ok(statuses)
    }

    pub fn refuse_repeated(sets: &[LoggedSet]) -> Result<(), Refusal> {
        let mut named: BTreeSet<&SetId> = BTreeSet::new();
        for set in sets {
            if !named.insert(set.id()) {
                return Err(Refusal::SetNamedTwice(set.id().clone()));
            }
        }

        Ok(())
    }

    pub fn refuse_set(
        set: &LoggedSet,
        workout: &LoggedWorkout,
        movements: &Movements,
        now: EpochMillis,
    ) -> Result<(), Refusal> {
        set.completed_at().refuse_ahead(now)?;
        if set.completed_at() < workout.workout().started_at() {
            return Err(Refusal::SetBeforeWorkout {
                completed_at: set.completed_at(),
                started_at: workout.workout().started_at(),
            });
        }

        refuse_entered_set(set, movements)?;
        log_set(set, Maker::Delta, Some(workout.workout()), movements)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::MovementId;
    use crate::movement::{Equipment, Pattern, SeedMovement, Seeds};
    use crate::values::{HeldLoad, Name, Reps};
    use crate::workout::{ClosedBy, Finish, Workout};

    fn at(minute: u64) -> EpochMillis {
        EpochMillis::new(1_000_000 + minute * 60_000)
    }

    fn set(id: &str, kg: f64, minute: u64) -> LoggedSet {
        LoggedSet::new(
            SetId::new(id).unwrap(),
            WorkoutId::new("workout-1").unwrap(),
            MovementId::new("back-squat").unwrap(),
            HeldLoad::new(kg).unwrap(),
            Reps::new(5).unwrap(),
            at(minute),
        )
    }

    fn workout() -> Workout {
        Workout::new(WorkoutId::new("workout-1").unwrap(), at(10))
    }

    fn run(
        sets: Vec<LoggedSet>,
        workout: Workout,
        claims: &[SetClaim],
    ) -> Result<Vec<SetStatus>, Refusal> {
        let squat = SeedMovement::new(
            MovementId::new("back-squat").unwrap(),
            Name::new("Back squat"),
            Pattern::Squat,
            Equipment::Barbell,
            Equipment::Barbell.step(),
            None,
        );
        let seeds = Seeds::new(vec![squat]);
        let movements = Movements::new(&seeds, vec![], vec![]);
        let held = Named::Alive(LoggedWorkout::new(workout, vec![]));

        LogSets::new(WorkoutId::new("workout-1").unwrap(), sets).run(
            &held,
            claims,
            &movements,
            at(60),
        )
    }

    #[test]
    fn a_resend_tells_what_became_of_each_set_and_logs_the_ones_that_never_landed() {
        let stands = SetClaim::new(Named::Alive(set("set-0001", 100.0, 20)), Some(true));
        let deleted = SetClaim::new(Named::Dead, Some(true));
        let free = SetClaim::new(Named::Unknown, None);
        let sent = || {
            vec![
                set("set-0001", 100.0, 20),
                set("set-0002", 100.0, 21),
                set("set-0003", 100.0, 22),
            ]
        };

        assert_eq!(
            run(sent(), workout(), &[stands.clone(), deleted, free.clone()]),
            Ok(vec![
                SetStatus::Replayed,
                SetStatus::Deleted,
                SetStatus::Created
            ])
        );

        let other = SetClaim::new(Named::Alive(set("set-0002", 90.0, 21)), Some(false));
        assert_eq!(
            run(sent(), workout(), &[stands, other, free]),
            Err(Refusal::IdTaken(RecordRef::Set(
                SetId::new("set-0002").unwrap()
            )))
        );
    }

    #[test]
    fn a_batch_names_the_set_it_was_refused_for() {
        let refused = |second: LoggedSet, workout: Workout| {
            let free = SetClaim::new(Named::Unknown, None);
            let sets = vec![set("set-0001", 100.0, 20), second];
            run(sets, workout, &[free.clone(), free]).unwrap_err().to_string()
        };
        let finished = workout().with_finish(Finish::new(at(30), Some(ClosedBy::Finish)));

        assert_eq!(
            [
                refused(set("set-0002", -20.0, 21), workout()),
                refused(set("set-0002", 100.0, 9), workout()),
                refused(set("set-0002", 100.0, 66), workout()),
                refused(set("set-0002", 100.0, 40), finished),
                refused(set("set-0001", 100.0, 21), workout()),
            ],
            [
                "set set-0002: movement back-squat is loaded with 0 kg or more, and -20 is not",
                "set set-0002: 1540000 is before the workout began, at 1600000",
                "set set-0002: 4960000 is 360000 ms after now, which is 4600000",
                "set set-0001: workout workout-1 is over",
                "set set-0001 is named twice",
            ]
        );
    }

    #[test]
    fn a_resend_into_a_workout_that_is_over_still_answers() {
        let finished = workout().with_finish(Finish::new(at(30), Some(ClosedBy::Finish)));
        let stands = SetClaim::new(Named::Alive(set("set-0001", 100.0, 20)), Some(true));

        assert_eq!(
            run(vec![set("set-0001", 100.0, 20)], finished, &[stands]),
            Ok(vec![SetStatus::Replayed])
        );
    }
}

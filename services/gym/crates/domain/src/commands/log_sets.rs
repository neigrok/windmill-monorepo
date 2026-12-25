use std::collections::BTreeSet;

use crate::errors::{RecordRef, Refusal};
use crate::ids::{SetId, WorkoutId};
use crate::intent::{Maker, Named};
use crate::movement::Movements;
use crate::rules::sets::{SetNumbers, log_set, refuse_entered_set};
use crate::time::EpochMillis;
use crate::workout::{LoggedSet, LoggedWorkout, NotedSet};

// What stands under a set's id: its record, and whether the set first logged there was this one.
#[derive(Clone, Debug, PartialEq)]
pub struct SetClaim {
    held: Named<NotedSet>,
    is_same_set: Option<bool>,
}

impl SetClaim {
    pub fn new(held: Named<NotedSet>, is_same_set: Option<bool>) -> SetClaim {
        SetClaim { held, is_same_set }
    }

    // What became of a set that was logged before, when it is sent again.
    pub fn outcome(&self, id: &SetId) -> SetOutcome {
        match &self.held {
            Named::Alive(noted) => SetOutcome::Replayed(noted.clone()),
            Named::Unknown | Named::Foreign | Named::Dead => SetOutcome::Deleted(id.clone()),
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

// What became of a set that was sent: the set as the log holds it, or its id where it was deleted since.
#[derive(Clone, Debug, PartialEq)]
pub enum SetOutcome {
    Created(NotedSet),
    Replayed(NotedSet),
    Deleted(SetId),
}

impl SetOutcome {
    pub fn name(&self) -> &'static str {
        match self {
            SetOutcome::Created(_) => "created",
            SetOutcome::Replayed(_) => "replayed",
            SetOutcome::Deleted(_) => "deleted",
        }
    }

    pub fn id(&self) -> &SetId {
        match self {
            SetOutcome::Created(noted) | SetOutcome::Replayed(noted) => noted.set().id(),
            SetOutcome::Deleted(id) => id,
        }
    }

    pub fn set(&self) -> Option<&NotedSet> {
        match self {
            SetOutcome::Created(noted) | SetOutcome::Replayed(noted) => Some(noted),
            SetOutcome::Deleted(_) => None,
        }
    }

    pub fn is_created(&self) -> bool {
        match self {
            SetOutcome::Created(_) => true,
            SetOutcome::Replayed(_) | SetOutcome::Deleted(_) => false,
        }
    }
}

// What a batch of sets came to, in the order they were sent, whether it was logged before, and whether its workout is gone.
#[derive(Clone, Debug, PartialEq)]
pub struct LoggedBatch {
    workout: WorkoutId,
    sets: Vec<SetOutcome>,
    is_replayed: bool,
    is_workout_deleted: bool,
}

impl LoggedBatch {
    pub fn new(workout: WorkoutId, sets: Vec<SetOutcome>, is_replayed: bool) -> LoggedBatch {
        LoggedBatch {
            workout,
            sets,
            is_replayed,
            is_workout_deleted: false,
        }
    }

    pub fn with_workout_deleted(self, is_workout_deleted: bool) -> LoggedBatch {
        LoggedBatch {
            is_workout_deleted,
            ..self
        }
    }

    pub fn workout(&self) -> &WorkoutId {
        &self.workout
    }

    pub fn sets(&self) -> &[SetOutcome] {
        &self.sets
    }

    pub fn is_replayed(&self) -> bool {
        self.is_replayed
    }

    pub fn is_workout_deleted(&self) -> bool {
        self.is_workout_deleted
    }
}

// Sets an agent logs into one workout, all of them or none.
#[derive(Clone, Debug, PartialEq)]
pub struct LogSets {
    workout: WorkoutId,
    sets: Vec<NotedSet>,
}

impl LogSets {
    // The most one call logs.
    pub const MOST: usize = 200;

    pub fn new(workout: WorkoutId, sets: Vec<NotedSet>) -> LogSets {
        LogSets { workout, sets }
    }

    pub fn workout(&self) -> &WorkoutId {
        &self.workout
    }

    pub fn sets(&self) -> &[NotedSet] {
        &self.sets
    }

    // `claims` are what stands under each set's id, in the order the sets were sent.
    pub fn run(
        &self,
        workout: &Named<LoggedWorkout>,
        claims: &[SetClaim],
        movements: &Movements,
        now: EpochMillis,
    ) -> Result<LoggedBatch, Refusal> {
        LogSets::refuse_repeated(&self.sets)?;

        let mut outcomes = Vec::with_capacity(self.sets.len());
        for (noted, claim) in self.sets.iter().zip(claims) {
            let set = noted.set();
            outcomes.push(match (&claim.held, claim.is_same_set) {
                (Named::Unknown, None) => SetOutcome::Created(noted.clone()),
                (Named::Alive(held), Some(true)) if held.set().workout() == &self.workout => {
                    SetOutcome::Replayed(held.clone())
                }
                (Named::Unknown | Named::Dead, Some(true)) => SetOutcome::Deleted(set.id().clone()),
                (Named::Dead, None) => {
                    return Err(Refusal::RecordDead(RecordRef::Set(set.id().clone())));
                }
                (Named::Alive(_), Some(true))
                | (Named::Alive(_) | Named::Foreign, None)
                | (Named::Foreign, Some(true))
                | (_, Some(false)) => {
                    return Err(Refusal::IdTaken(RecordRef::Set(set.id().clone())));
                }
            });
        }
        if !outcomes.iter().any(SetOutcome::is_created) {
            let is_workout_deleted = matches!(workout, Named::Dead);
            return Ok(LoggedBatch::new(self.workout.clone(), outcomes, true)
                .with_workout_deleted(is_workout_deleted));
        }

        let workout = workout.standing(RecordRef::Workout(self.workout.clone()))?;
        let mut numbers = SetNumbers::new(&workout.sets().iter().collect::<Vec<_>>());
        for outcome in &mut outcomes {
            if let SetOutcome::Created(noted) = outcome {
                let set = noted.set();
                let number = LogSets::refuse_set(set, workout, movements, now)
                    .and_then(|()| numbers.land(set))
                    .map_err(|because| Refusal::SetRefused {
                        set: set.id().clone(),
                        because: Box::new(because),
                    })?;
                *noted = noted.clone().with_number(number);
            }
        }
        Ok(LoggedBatch::new(self.workout.clone(), outcomes, false))
    }

    pub fn refuse_repeated(sets: &[NotedSet]) -> Result<(), Refusal> {
        let mut named: BTreeSet<&SetId> = BTreeSet::new();
        for set in sets.iter().map(NotedSet::set) {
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
    use crate::values::{HeldLoad, Name, Reps, SetNumber};
    use crate::workout::{ClosedBy, Finish, Workout};

    fn at(minute: u64) -> EpochMillis {
        EpochMillis::new(1_000_000 + minute * 60_000)
    }

    fn set(id: &str, kg: f64, minute: u64) -> NotedSet {
        let set = LoggedSet::new(
            SetId::new(id).unwrap(),
            WorkoutId::new("workout-1").unwrap(),
            MovementId::new("back-squat").unwrap(),
            HeldLoad::new(kg).unwrap(),
            Reps::new(5).unwrap(),
            at(minute),
        );
        NotedSet::new(set, "Easy".to_owned())
    }

    fn workout() -> Workout {
        Workout::new(WorkoutId::new("workout-1").unwrap(), at(10))
    }

    fn run(
        sets: Vec<NotedSet>,
        workout: Workout,
        claims: &[SetClaim],
    ) -> Result<LoggedBatch, Refusal> {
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
        let first = set("set-0000", 100.0, 11).with_number(SetNumber::new(4).unwrap());
        let held = Named::Alive(LoggedWorkout::new(workout, vec![first.set().clone()]));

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

        let logged = run(sent(), workout(), &[stands.clone(), deleted, free.clone()]);
        let outcomes = vec![
            SetOutcome::Replayed(set("set-0001", 100.0, 20)),
            SetOutcome::Deleted(SetId::new("set-0002").unwrap()),
            SetOutcome::Created(set("set-0003", 100.0, 22).with_number(SetNumber::new(5).unwrap())),
        ];
        assert_eq!(
            logged,
            Ok(LoggedBatch::new(workout().id().clone(), outcomes, false))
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
        let refused = |second: NotedSet, workout: Workout| {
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
                "set set-0002: movement back-squat is loaded with 0 kg or more, and this load is below it",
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

        let outcomes = vec![SetOutcome::Replayed(set("set-0001", 100.0, 20))];
        assert_eq!(
            run(vec![set("set-0001", 100.0, 20)], finished, &[stands]),
            Ok(LoggedBatch::new(workout().id().clone(), outcomes, true))
        );
    }
}

use crate::changes::{Change, Changes, NewWorkout};
use crate::commands::close_stale_workouts::close_stale_workouts;
use crate::errors::{RecordRef, Refusal};
use crate::ids::{RoutineId, WorkoutId};
use crate::intent::Named;
use crate::routine::Routine;
use crate::time::EpochMillis;
use crate::workout::{LoggedWorkout, Workout};

// A start under the workout id its device minted, from a routine or from none.
#[derive(Clone, Debug, PartialEq)]
pub struct StartWorkout {
    id: WorkoutId,
    started_at: EpochMillis,
    routine: Option<Named<Routine>>,
    joins_open: bool,
}

// Which workout answers a start. Only a created one takes the start's id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StartAnswer {
    Created(WorkoutId),
    Joined(WorkoutId),
    Standing(WorkoutId),
    Deleted(WorkoutId),
}

impl StartAnswer {
    pub fn workout(&self) -> &WorkoutId {
        match self {
            StartAnswer::Created(workout)
            | StartAnswer::Joined(workout)
            | StartAnswer::Standing(workout)
            | StartAnswer::Deleted(workout) => workout,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Started {
    changes: Changes,
    answer: StartAnswer,
}

impl Started {
    pub fn new(changes: Changes, answer: StartAnswer) -> Started {
        Started { changes, answer }
    }

    pub fn changes(&self) -> &Changes {
        &self.changes
    }

    pub fn answer(&self) -> &StartAnswer {
        &self.answer
    }
}

impl StartWorkout {
    pub fn new(
        id: WorkoutId,
        started_at: EpochMillis,
        routine: Option<Named<Routine>>,
        joins_open: bool,
    ) -> StartWorkout {
        StartWorkout {
            id,
            started_at,
            routine,
            joins_open,
        }
    }

    // What a door refuses of a workout it would begin: one ahead of the clock, or of a routine that is not there.
    pub fn refuse_beginning(
        &self,
        routine: Option<&RoutineId>,
        now: EpochMillis,
    ) -> Result<(), Refusal> {
        self.started_at.refuse_ahead(now)?;
        if let (Some(id), Some(routine)) = (routine, &self.routine) {
            routine.standing(RecordRef::Routine(id.clone()))?;
        }

        Ok(())
    }

    // `held` is what stands under the start's own id, `open` the account's open workouts.
    pub fn run(
        self,
        held: &Named<Workout>,
        open: &[LoggedWorkout],
        now: EpochMillis,
    ) -> Result<Started, Refusal> {
        let mut changes = close_stale_workouts(open, now);

        match held {
            Named::Alive(_) => return Ok(Started::new(changes, StartAnswer::Standing(self.id))),
            Named::Dead => return Ok(Started::new(changes, StartAnswer::Deleted(self.id))),
            Named::Unknown | Named::Foreign => {}
        }

        let still_open = open
            .iter()
            .filter(|workout| !workout.is_stale(now))
            .max_by_key(|workout| (workout.workout().started_at(), workout.id()));
        if let Some(workout) = still_open {
            if !self.joins_open {
                return Err(Refusal::WorkoutOpen(workout.id().clone()));
            }
            return Ok(Started::new(
                changes,
                StartAnswer::Joined(workout.id().clone()),
            ));
        }

        let workout = Workout::new(self.id.clone(), self.started_at);
        changes.add(Change::WorkoutCreated(NewWorkout::new(
            workout,
            self.routine.as_ref(),
        )));
        Ok(Started::new(changes, StartAnswer::Created(self.id)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::changes::RoutineTaken;
    use crate::ids::{MovementId, RoutineId};
    use crate::plan::{Plan, PlanEntry, Targets};
    use crate::values::{Name, Revision};
    use crate::workout::{ClosedBy, Finish};

    fn started(id: &str, at: EpochMillis) -> LoggedWorkout {
        LoggedWorkout::new(Workout::new(WorkoutId::new(id).unwrap(), at), vec![])
    }

    fn start(joins_open: bool) -> StartWorkout {
        let started_at = EpochMillis::new(1_800_100_000_000);
        StartWorkout::new(
            WorkoutId::new("workout-9").unwrap(),
            started_at,
            None,
            joins_open,
        )
    }

    #[test]
    fn a_start_joins_the_open_workout_and_writes_nothing_under_its_own_id() {
        let now = EpochMillis::new(1_800_100_000_000);
        let open = [started("workout-1", EpochMillis::new(1_800_099_000_000))];

        assert_eq!(
            start(true).run(&Named::Unknown, &open, now),
            Ok(Started::new(
                Changes::default(),
                StartAnswer::Joined(WorkoutId::new("workout-1").unwrap())
            ))
        );

        let refusal = start(false).run(&Named::Unknown, &open, now).unwrap_err();
        assert_eq!(refusal.code(), "session-open");
        assert_eq!(refusal.to_string(), "workout workout-1 is open");
    }

    #[test]
    fn a_start_closes_a_stale_workout_before_it_begins_its_own() {
        let now = EpochMillis::new(1_800_100_000_000);
        let stale_at = EpochMillis::new(1_800_000_000_000);
        let own = Workout::new(WorkoutId::new("workout-9").unwrap(), now);

        assert_eq!(
            start(false).run(&Named::Unknown, &[started("workout-1", stale_at)], now),
            Ok(Started::new(
                Changes::new(vec![
                    Change::WorkoutFinished {
                        workout: WorkoutId::new("workout-1").unwrap(),
                        finish: Finish::new(stale_at, Some(ClosedBy::Stale)),
                    },
                    Change::WorkoutCreated(NewWorkout::new(own.clone(), None)),
                ]),
                StartAnswer::Created(own.id().clone())
            ))
        );
    }

    #[test]
    fn a_start_sent_again_answers_what_stands_under_its_id() {
        let now = EpochMillis::new(1_800_100_000_000);
        let own = Workout::new(WorkoutId::new("workout-9").unwrap(), now);
        let answered = |held: Named<Workout>| {
            let started = start(false).run(&held, &[], now).unwrap();
            (started.changes().is_empty(), started.answer().clone())
        };

        assert_eq!(
            answered(Named::Alive(own.clone())),
            (true, StartAnswer::Standing(own.id().clone()))
        );
        assert_eq!(
            answered(Named::Dead),
            (true, StartAnswer::Deleted(own.id().clone()))
        );
        assert_eq!(
            answered(Named::Foreign),
            (false, StartAnswer::Created(own.id().clone()))
        );
    }

    #[test]
    fn a_start_freezes_its_routine_s_lines_and_an_unreadable_one_leaves_no_plan() {
        let now = EpochMillis::new(1_800_100_000_000);
        let line = PlanEntry::new(MovementId::new("squat").unwrap(), Targets::new(None, None));
        let routine = Routine::new(
            RoutineId::new("routine-1").unwrap(),
            Name::new("Leg day"),
            vec![line.clone()],
        )
        .with_revision(Revision::new(3).unwrap());
        let created = |named: Named<Routine>| {
            let id = WorkoutId::new("workout-9").unwrap();
            let start = StartWorkout::new(id, now, Some(named), false);
            let started = start.run(&Named::Unknown, &[], now).unwrap();
            started.changes().clone()
        };

        let own = Workout::new(WorkoutId::new("workout-9").unwrap(), now);
        let link = Some(routine.id().clone());
        let planned = own
            .clone()
            .with_routine(link.clone(), link)
            .with_plan(Plan::new("Leg day".to_owned(), vec![line]));

        let from_routine = created(Named::Alive(routine));
        let [Change::WorkoutCreated(new)] = from_routine.all() else {
            panic!("a start alone creates one workout: {from_routine:?}");
        };
        assert_eq!(new.workout(), &planned);
        assert_eq!(
            new.routine(),
            RoutineTaken::Frozen {
                revision: Some(Revision::new(3).unwrap()),
            }
        );

        let from_foreign = created(Named::Foreign);
        let [Change::WorkoutCreated(new)] = from_foreign.all() else {
            panic!("a start alone creates one workout: {from_foreign:?}");
        };
        assert_eq!(new.workout(), &own);
        assert_eq!(new.routine(), RoutineTaken::Unreadable);
    }
}

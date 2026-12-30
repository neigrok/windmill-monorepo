use std::collections::BTreeSet;

use crate::changes::{Change, Changes, NewWorkout};
use crate::commands::close_stale_workouts::close_stale_workouts;
use crate::commands::log_sets::{LoggedBatch, SetClaim, SetOutcome};
use crate::errors::{RecordRef, Refusal};
use crate::ids::{RoutineId, SetId, WorkoutId};
use crate::intent::Named;
use crate::movement::Movements;
use crate::routine::Routine;
use crate::rules::sets::{SetNumbers, refuse_entered_set};
use crate::time::EpochMillis;
use crate::workout::{ClosedBy, Finish, LoggedWorkout, NotedSet, Span, Workout};

// A workout that is already over, whole: its time, its sets in the order they were sent, and the routine it followed.
#[derive(Clone, Debug, PartialEq)]
pub struct ImportWorkout {
    id: WorkoutId,
    span: Span,
    routine: Option<Named<Routine>>,
    sets: Vec<NotedSet>,
}

impl ImportWorkout {
    pub fn new(
        id: WorkoutId,
        span: Span,
        routine: Option<Named<Routine>>,
        sets: Vec<NotedSet>,
    ) -> ImportWorkout {
        ImportWorkout {
            id,
            span,
            routine,
            sets,
        }
    }

    // What a door refuses of an import besides: a routine that is not there, and a set no one could log.
    pub fn refuse_entered(
        &self,
        routine: Option<&RoutineId>,
        claims: &[SetClaim],
        movements: &Movements,
    ) -> Result<(), Refusal> {
        if let (Some(id), Some(routine)) = (routine, &self.routine) {
            routine.standing(RecordRef::Routine(id.clone()))?;
        }

        for (set, claim) in self.sets.iter().map(NotedSet::set).zip(claims) {
            claim.refuse_spent(set.id())?;
            refuse_entered_set(set, movements).map_err(|because| Refusal::SetRefused {
                set: set.id().clone(),
                because: Box::new(because),
            })?;
        }
        Ok(())
    }

    // The sets as they land, each numbered among its movement's in the order they were sent.
    pub fn logged(&self) -> Result<LoggedBatch, Refusal> {
        let mut numbers = SetNumbers::default();
        let sets = self.sets.iter().map(|noted| {
            let number = numbers.land(noted.set())?;
            Ok(SetOutcome::Created(noted.clone().with_number(number)))
        });

        let sets = sets.collect::<Result<Vec<_>, Refusal>>()?;
        Ok(LoggedBatch::new(self.id.clone(), sets, false))
    }

    // `finished` are the finished workouts whose time may cross this one's. One this import closes is not yet among them.
    pub fn run(
        self,
        held: &Named<Workout>,
        open: &[LoggedWorkout],
        finished: &[Workout],
        now: EpochMillis,
    ) -> Result<Changes, Refusal> {
        match held {
            Named::Alive(_) | Named::Dead => return Err(Refusal::WorkoutHeld(self.id)),
            Named::Foreign => return Err(Refusal::WorkoutIdTaken(self.id)),
            Named::Unknown => {}
        }

        let mut named: BTreeSet<&SetId> = BTreeSet::new();
        for set in self.sets.iter().map(NotedSet::set) {
            if !named.insert(set.id()) {
                return Err(Refusal::SetNamedTwice(set.id().clone()));
            }
        }

        self.span.refuse_impossible(now)?;
        for set in self.sets.iter().map(NotedSet::set) {
            self.span.refuse_outside(set.id(), set.completed_at())?;
        }
        self.span.refuse_overlap(&self.id, finished)?;

        let workout = Workout::new(self.id, self.span.started_at())
            .with_finish(Finish::new(self.span.finished_at(), Some(ClosedBy::Finish)));
        let created = Change::WorkoutCreated(NewWorkout::new(workout, self.routine.as_ref()));

        let mut changes = close_stale_workouts(open, now);
        changes.add(created);
        changes.merge(Changes::new(
            self.sets.into_iter().map(Change::SetLogged).collect(),
        ));
        Ok(changes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::MovementId;
    use crate::values::{HeldLoad, Reps};
    use crate::workout::LoggedSet;

    fn set(id: &str, completed_at: EpochMillis) -> NotedSet {
        let set = LoggedSet::new(
            SetId::new(id).unwrap(),
            WorkoutId::new("workout-9").unwrap(),
            MovementId::new("squat").unwrap(),
            HeldLoad::new(100.0).unwrap(),
            Reps::new(5).unwrap(),
            completed_at,
        );
        NotedSet::new(set, "Easy".to_owned())
    }

    fn import(span: Span, sets: Vec<NotedSet>) -> ImportWorkout {
        ImportWorkout::new(WorkoutId::new("workout-9").unwrap(), span, None, sets)
    }

    #[test]
    fn an_import_logs_a_finished_workout_and_closes_a_stale_one_it_does_not_answer_to() {
        let now = EpochMillis::new(1_800_100_000_000);
        let stale_at = EpochMillis::new(1_800_000_000_000);
        let span = Span::new(stale_at, EpochMillis::new(1_800_003_600_000));
        let stale = LoggedWorkout::new(
            Workout::new(WorkoutId::new("workout-1").unwrap(), stale_at),
            vec![],
        );
        let sets = vec![set("set-0002", stale_at), set("set-0001", stale_at)];

        let own = Workout::new(WorkoutId::new("workout-9").unwrap(), span.started_at())
            .with_finish(Finish::new(span.finished_at(), Some(ClosedBy::Finish)));
        assert_eq!(
            import(span, sets.clone()).run(&Named::Unknown, &[stale], &[], now),
            Ok(Changes::new(vec![
                Change::WorkoutFinished {
                    workout: WorkoutId::new("workout-1").unwrap(),
                    finish: Finish::new(stale_at, Some(ClosedBy::Stale)),
                },
                Change::WorkoutCreated(NewWorkout::new(own, None)),
                Change::SetLogged(sets[0].clone()),
                Change::SetLogged(sets[1].clone()),
            ]))
        );
    }

    #[test]
    fn an_import_is_refused_under_a_taken_id_or_out_of_its_time() {
        let now = EpochMillis::new(1_800_100_000_000);
        let started_at = EpochMillis::new(1_800_000_000_000);
        let finished_at = EpochMillis::new(1_800_003_600_000);
        let span = Span::new(started_at, finished_at);
        let own = Workout::new(WorkoutId::new("workout-9").unwrap(), started_at);
        let crossed = Workout::new(WorkoutId::new("workout-1").unwrap(), started_at)
            .with_finish(Finish::new(started_at, None));
        let before = EpochMillis::new(started_at.millis() - 1);
        let after = EpochMillis::new(finished_at.millis() + 1);
        let ahead = EpochMillis::new(now.millis() + 1);

        let refused = |held: Named<Workout>, span: Span, sets: Vec<NotedSet>| {
            let refusal = import(span, sets)
                .run(&held, &[], std::slice::from_ref(&crossed), now)
                .unwrap_err();
            (refusal.code(), refusal.to_string())
        };
        let twice = vec![set("set-0001", started_at), set("set-0001", finished_at)];
        let refusals = [
            refused(Named::Alive(own), span, vec![]),
            refused(Named::Dead, span, vec![]),
            refused(Named::Foreign, span, vec![]),
            refused(Named::Unknown, span, twice),
            refused(Named::Unknown, Span::new(finished_at, started_at), vec![]),
            refused(Named::Unknown, Span::new(started_at, ahead), vec![]),
            refused(Named::Unknown, span, vec![set("set-0001", before)]),
            refused(Named::Unknown, span, vec![set("set-0001", after)]),
            refused(Named::Unknown, span, vec![]),
        ];

        assert_eq!(
            refusals.each_ref().map(|(code, _)| *code),
            [
                "payload-conflict",
                "payload-conflict",
                "id-taken",
                "invalid",
                "bad-instant",
                "bad-instant",
                "bad-instant",
                "bad-instant",
                "session-overlap"
            ]
        );
        assert_eq!(
            refusals.map(|(_, reason)| reason),
            [
                "the account has already used workout id workout-9",
                "the account has already used workout id workout-9",
                "workout id workout-9 is another account's",
                "set set-0001 is named twice",
                "the workout would finish at 1800000000000, before it started at 1800003600000",
                "the workout would finish at 1800100000001, and it is 1800100000000 now",
                "set set-0001 was done at 1799999999999, outside the workout's 1800000000000 to 1800003600000",
                "set set-0001 was done at 1800003600001, outside the workout's 1800000000000 to 1800003600000",
                "its time crosses workout workout-1",
            ]
        );
    }
}

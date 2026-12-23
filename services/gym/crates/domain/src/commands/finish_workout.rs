use crate::changes::{Change, Changes};
use crate::errors::{RecordRef, Refusal};
use crate::ids::WorkoutId;
use crate::intent::Named;
use crate::time::EpochMillis;
use crate::workout::{ClosedBy, Finish, LoggedWorkout};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FinishWorkout {
    id: WorkoutId,
    finished_at: EpochMillis,
}

impl FinishWorkout {
    pub fn new(id: WorkoutId, finished_at: EpochMillis) -> FinishWorkout {
        FinishWorkout { id, finished_at }
    }

    // The end the workout comes to, which may be the one it has.
    pub fn landing(&self, workout: &LoggedWorkout) -> Result<Finish, Refusal> {
        // A set stamped by a clock ahead of the server's can be later than the finish that reached it.
        let started_at = workout.workout().started_at();
        let landing = self.finished_at.max(workout.last_activity());
        if landing == EpochMillis::EPOCH || landing < started_at {
            return Err(Refusal::FinishUndated {
                started_at,
                landing,
            });
        }

        let at = match workout.workout().finish() {
            None => landing,
            Some(finish) if !finish.is_stale() => return Ok(finish),
            Some(stale) if stale.allows(landing) => landing.max(stale.at()),
            Some(stale) => stale.at(),
        };
        Ok(Finish::new(at, Some(ClosedBy::Finish)))
    }

    pub fn run(self, held: &Named<LoggedWorkout>) -> Result<Changes, Refusal> {
        let workout = held.standing(RecordRef::Workout(self.id.clone()))?;
        let finish = self.landing(workout)?;
        if workout.workout().finish() == Some(finish) {
            return Ok(Changes::default());
        }

        Ok(Changes::new(vec![Change::WorkoutFinished {
            workout: self.id,
            finish,
        }]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::{MovementId, SetId};
    use crate::values::{HeldLoad, Reps};
    use crate::workout::{LoggedSet, Workout};

    // A workout begun at 1,800,000,000,000 with one set an hour in.
    fn workout(finish: Option<Finish>) -> LoggedWorkout {
        let id = WorkoutId::new("workout-1").unwrap();
        let set = LoggedSet::new(
            SetId::new("set-0001").unwrap(),
            id.clone(),
            MovementId::new("squat").unwrap(),
            HeldLoad::new(100.0).unwrap(),
            Reps::new(5).unwrap(),
            EpochMillis::new(1_800_003_600_000),
        );

        let open = LoggedWorkout::new(
            Workout::new(id, EpochMillis::new(1_800_000_000_000)),
            vec![set],
        );
        match finish {
            Some(finish) => open.with_finish(finish),
            None => open,
        }
    }

    fn finished_at(held: LoggedWorkout, asked: EpochMillis) -> Result<Changes, Refusal> {
        let finish = FinishWorkout::new(WorkoutId::new("workout-1").unwrap(), asked);
        finish.run(&Named::Alive(held))
    }

    fn lands(at: EpochMillis) -> Result<Changes, Refusal> {
        Ok(Changes::new(vec![Change::WorkoutFinished {
            workout: WorkoutId::new("workout-1").unwrap(),
            finish: Finish::new(at, Some(ClosedBy::Finish)),
        }]))
    }

    #[test]
    fn a_finish_lands_no_earlier_than_the_last_set() {
        let last_set_at = EpochMillis::new(1_800_003_600_000);
        let later = EpochMillis::new(1_800_005_400_000);

        assert_eq!(finished_at(workout(None), later), lands(later));
        assert_eq!(
            finished_at(workout(None), EpochMillis::new(1_800_000_600_000)),
            lands(last_set_at)
        );
    }

    #[test]
    fn a_finish_after_a_stale_close_replaces_its_guess_within_four_hours_of_it() {
        let closed_at = EpochMillis::new(1_800_003_600_000);
        let stale = workout(Some(Finish::new(closed_at, Some(ClosedBy::Stale))));
        let last_allowed = closed_at.after(Workout::STALE_AFTER);
        let too_late = EpochMillis::new(last_allowed.millis() + 1);

        assert_eq!(
            finished_at(stale.clone(), last_allowed),
            lands(last_allowed)
        );
        assert_eq!(finished_at(stale.clone(), too_late), lands(closed_at));

        let continued_to = EpochMillis::new(1_800_007_200_000);
        let continued = workout(Some(Finish::new(continued_to, Some(ClosedBy::Stale))));
        assert_eq!(finished_at(continued, closed_at), lands(continued_to));
    }

    #[test]
    fn a_workout_its_lifter_finished_stays_finished_where_it_was() {
        let at = EpochMillis::new(1_800_005_400_000);
        let later = EpochMillis::new(1_800_009_000_000);
        let named = workout(Some(Finish::new(at, Some(ClosedBy::Finish))));
        let unnamed = workout(Some(Finish::new(at, None)));

        assert_eq!(finished_at(named, later), Ok(Changes::default()));
        assert_eq!(finished_at(unnamed, later), Ok(Changes::default()));
    }

    #[test]
    fn a_finish_needs_a_workout_that_stands_and_an_instant_after_its_start() {
        let started_at = EpochMillis::new(1_800_000_000_000);
        let empty = |at: EpochMillis| {
            LoggedWorkout::new(
                Workout::new(WorkoutId::new("workout-1").unwrap(), at),
                vec![],
            )
        };
        let refused = |held: Named<LoggedWorkout>| {
            let id = WorkoutId::new("workout-1").unwrap();
            let refusal = FinishWorkout::new(id, EpochMillis::EPOCH).run(&held).unwrap_err();
            (refusal.code(), refusal.to_string())
        };

        assert_eq!(
            [
                refused(Named::Unknown),
                refused(Named::Foreign),
                refused(Named::Dead),
                refused(Named::Alive(empty(EpochMillis::EPOCH))),
            ],
            [
                (
                    "unknown-record",
                    "the account holds no workout workout-1".to_owned()
                ),
                (
                    "unknown-record",
                    "the account holds no workout workout-1".to_owned()
                ),
                ("record-dead", "workout workout-1 is deleted".to_owned()),
                (
                    "bad-instant",
                    "the finish would land at 0 on a workout started at 0".to_owned()
                ),
            ]
        );
        assert_eq!(
            finished_at(empty(started_at), EpochMillis::EPOCH),
            lands(started_at)
        );
    }
}

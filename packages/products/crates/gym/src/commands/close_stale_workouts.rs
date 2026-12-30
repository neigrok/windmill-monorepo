use crate::changes::{Change, Changes};
use crate::time::EpochMillis;
use crate::workout::LoggedWorkout;

// The rule allows one open workout. Data from before it may hold more, and each is closed by its own last activity.
pub fn close_stale_workouts(open: &[LoggedWorkout], now: EpochMillis) -> Changes {
    let closed = open
        .iter()
        .filter_map(|workout| {
            workout.stale_finish(now).map(|finish| Change::WorkoutFinished {
                workout: workout.id().clone(),
                finish,
            })
        })
        .collect();

    Changes::new(closed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::{MovementId, SetId, WorkoutId};
    use crate::values::{HeldLoad, Reps};
    use crate::workout::{ClosedBy, Finish, LoggedSet, Workout};

    #[test]
    fn a_workout_with_nothing_done_for_four_hours_is_closed_at_its_last_activity() {
        let started_at = EpochMillis::new(1_800_000_000_000);
        let last_set_at = EpochMillis::new(1_800_003_600_000);

        let empty = LoggedWorkout::new(
            Workout::new(WorkoutId::new("workout-1").unwrap(), started_at),
            vec![],
        );
        let set = LoggedSet::new(
            SetId::new("set-0001").unwrap(),
            WorkoutId::new("workout-2").unwrap(),
            MovementId::new("squat").unwrap(),
            HeldLoad::new(100.0).unwrap(),
            Reps::new(5).unwrap(),
            last_set_at,
        );
        let active = LoggedWorkout::new(
            Workout::new(WorkoutId::new("workout-2").unwrap(), started_at),
            vec![set],
        );
        let open = [empty, active];

        let closed = |id: &str, at: EpochMillis| Change::WorkoutFinished {
            workout: WorkoutId::new(id).unwrap(),
            finish: Finish::new(at, Some(ClosedBy::Stale)),
        };
        assert_eq!(
            close_stale_workouts(&open, started_at.after(Workout::STALE_AFTER)),
            Changes::new(vec![closed("workout-1", started_at)])
        );
        assert_eq!(
            close_stale_workouts(&open, last_set_at.after(Workout::STALE_AFTER)),
            Changes::new(vec![
                closed("workout-1", started_at),
                closed("workout-2", last_set_at)
            ])
        );
    }
}

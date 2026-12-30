use std::time::Duration;

use crate::ids::WorkoutId;
use crate::movement::Movement;
use crate::reads::progress::{Mark, Progress};
use crate::reads::standing::Bests;
use crate::routine::Routine;
use crate::time::EpochMillis;
use crate::values::Name;
use crate::workout::{LoggedSet, LoggedWorkout};

// A day a movement was trained, with its sets of it in the order they were done.
#[derive(Clone, Debug, PartialEq)]
pub struct MovementDay {
    workout: WorkoutId,
    started_at: EpochMillis,
    sets: Vec<LoggedSet>,
}

impl MovementDay {
    pub fn new(workout: &LoggedWorkout, movement: &Movement) -> MovementDay {
        MovementDay {
            workout: workout.id().clone(),
            started_at: workout.workout().started_at(),
            sets: workout.movement_sets(movement.id()).into_iter().cloned().collect(),
        }
    }

    pub fn workout(&self) -> &WorkoutId {
        &self.workout
    }

    pub fn started_at(&self) -> EpochMillis {
        self.started_at
    }

    pub fn sets(&self) -> &[LoggedSet] {
        &self.sets
    }
}

// Everything the log says of one movement: what it is, the routines that ask for it, its bests and its last days.
#[derive(Clone, Debug, PartialEq)]
pub struct MovementRecord {
    movement: Movement,
    routine_names: Vec<Name>,
    workout_count: usize,
    best: Option<Mark>,
    heaviest: Option<Mark>,
    recent_estimates: Vec<Mark>,
    ladder: Vec<Mark>,
    recent_days: Vec<MovementDay>,
}

impl MovementRecord {
    pub const RECENT_DAY_COUNT: usize = 10;
    // The window of the estimates' chart, the only one on the page.
    pub const CHARTED: Duration = Duration::from_secs(12 * 7 * 24 * 60 * 60);

    pub fn new(
        movement: Movement,
        routines: &[Routine],
        workouts: &[LoggedWorkout],
        now: EpochMillis,
    ) -> MovementRecord {
        let mut routines_with_it: Vec<&Routine> =
            routines.iter().filter(|routine| routine.asks_for(movement.id())).collect();
        order::sort_by_key(&mut routines_with_it, |routine| {
            (routine.position(), routine.id())
        });

        let mut trained: Vec<&LoggedWorkout> = workouts
            .iter()
            .filter(|workout| !workout.workout().is_open() && workout.has_logged(movement.id()))
            .collect();
        order::sort_by_key(&mut trained, |workout| {
            (workout.workout().started_at(), workout.id())
        });

        let progress = Progress::new(&trained);
        let series = progress.series(movement.id());
        let bests = series.bests();
        let charted_from = now.before(MovementRecord::CHARTED);
        let mut ladder = series.ladder();
        ladder.reverse();

        MovementRecord {
            routine_names: routines_with_it.iter().map(|routine| routine.name().clone()).collect(),
            workout_count: series.workout_count(),
            best: bests.as_ref().and_then(Bests::estimate),
            heaviest: bests.as_ref().map(Bests::heaviest),
            recent_estimates: series
                .estimated()
                .into_iter()
                .filter(|mark| charted_from <= mark.at() && mark.at() <= now)
                .collect(),
            ladder,
            recent_days: trained
                .iter()
                .rev()
                .take(MovementRecord::RECENT_DAY_COUNT)
                .map(|workout| MovementDay::new(workout, &movement))
                .collect(),
            movement,
        }
    }

    pub fn movement(&self) -> &Movement {
        &self.movement
    }

    // In the program's order.
    pub fn routine_names(&self) -> &[Name] {
        &self.routine_names
    }

    pub fn workout_count(&self) -> usize {
        self.workout_count
    }

    pub fn best(&self) -> Option<Mark> {
        self.best
    }

    pub fn heaviest(&self) -> Option<Mark> {
        self.heaviest
    }

    pub fn recent_estimates(&self) -> &[Mark] {
        &self.recent_estimates
    }

    // Every estimate that was the best when it was lifted, newest first; the last one is the baseline.
    pub fn ladder(&self) -> &[Mark] {
        &self.ladder
    }

    // Newest first.
    pub fn recent_days(&self) -> &[MovementDay] {
        &self.recent_days
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::{MovementId, RoutineId, SetId};
    use crate::movement::{Equipment, Pattern, SeedMovement, Step};
    use crate::plan::{PlanEntry, Targets};
    use crate::values::{HeldLoad, Name, Reps};
    use crate::workout::{ClosedBy, Finish, Workout};

    fn squat() -> Movement {
        let seed = SeedMovement::new(
            MovementId::new("squat").unwrap(),
            Name::new("Squat"),
            Pattern::Squat,
            Equipment::Barbell,
            Step::new(2.5).unwrap(),
            None,
        );
        Movement::seed(&seed, None)
    }

    // A workout of one squat for five.
    fn workout(id: &str, at: EpochMillis, kg: f64) -> LoggedWorkout {
        let id = WorkoutId::new(id).unwrap();
        let set = LoggedSet::new(
            SetId::new(&format!("{}-set", id.as_str())).unwrap(),
            id.clone(),
            MovementId::new("squat").unwrap(),
            HeldLoad::new(kg).unwrap(),
            Reps::new(5).unwrap(),
            at,
        );
        LoggedWorkout::new(Workout::new(id, at), vec![set])
    }

    #[test]
    fn a_record_charts_twelve_weeks_lists_ten_days_and_climbs_by_the_estimates_it_states() {
        let now = EpochMillis::new(1_800_000_000_000);
        let days_ago = |count: u64| EpochMillis::new(now.millis() - count * 86_400_000);
        let finished = |id: &str, at: EpochMillis, kg: f64| {
            workout(id, at, kg).with_finish(Finish::new(at, Some(ClosedBy::Finish)))
        };
        let window = days_ago(84);
        let before_window = EpochMillis::new(window.millis() - 1);
        let ahead = EpochMillis::new(now.millis() + 1);
        let workouts = [
            finished("workout-12", ahead, 90.0),
            finished("workout-11", now, 90.0),
            finished("workout-10", days_ago(10), 90.0),
            finished("workout-09", days_ago(20), 90.0),
            finished("workout-08", days_ago(30), 90.0),
            finished("workout-07", days_ago(40), 90.0),
            finished("workout-06", days_ago(50), 90.0),
            finished("workout-05", days_ago(60), 90.0),
            finished("workout-04", days_ago(70), 100.1),
            finished("workout-03", days_ago(80), 100.1),
            finished("workout-02", window, 100.05),
            finished("workout-01", before_window, 100.0),
            workout("workout-00", days_ago(1), 200.0),
        ];

        let record = MovementRecord::new(squat(), &[], &workouts, now);
        let read = |marks: &[Mark]| -> Vec<(EpochMillis, f64)> {
            marks.iter().map(|mark| (mark.at(), mark.load().kg())).collect()
        };
        assert_eq!(record.workout_count(), 12);
        assert_eq!(
            read(record.ladder()),
            [(days_ago(80), 100.1), (before_window, 100.0)]
        );
        assert_eq!(read(record.best().as_slice()), [(days_ago(80), 100.1)]);
        assert_eq!(read(record.heaviest().as_slice()), [(days_ago(80), 100.1)]);

        let charted = read(record.recent_estimates());
        assert_eq!(charted.len(), 10);
        assert_eq!(charted.first(), Some(&(window, 100.05)));
        assert_eq!(charted.last(), Some(&(now, 90.0)));

        let recent_days: Vec<&str> =
            record.recent_days().iter().map(|day| day.workout().as_str()).collect();
        assert_eq!(
            recent_days,
            [
                "workout-12",
                "workout-11",
                "workout-10",
                "workout-09",
                "workout-08",
                "workout-07",
                "workout-06",
                "workout-05",
                "workout-04",
                "workout-03",
            ]
        );
    }

    #[test]
    fn a_record_names_the_routines_that_ask_for_the_movement_in_the_program_s_order() {
        let routine = |id: &str, position: u32, movement: &str| {
            let line = PlanEntry::new(MovementId::new(movement).unwrap(), Targets::new(None, None));
            Routine::new(RoutineId::new(id).unwrap(), Name::new(id), vec![line])
                .with_position(position)
        };
        let routines = [
            routine("routine-3", 1, "squat"),
            routine("routine-2", 1, "squat"),
            routine("routine-1", 0, "press"),
            routine("routine-4", 0, "squat"),
        ];

        let record = MovementRecord::new(squat(), &routines, &[], EpochMillis::EPOCH);
        let routine_names: Vec<&str> = record.routine_names().iter().map(Name::as_str).collect();
        assert_eq!(routine_names, ["routine-4", "routine-2", "routine-3"]);
    }
}

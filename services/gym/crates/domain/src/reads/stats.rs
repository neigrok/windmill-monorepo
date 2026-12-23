use std::collections::{BTreeMap, BTreeSet};
use std::iter::successors;

use crate::ids::MovementId;
use crate::reads::progress::{Mark, MovementFact, Progress};
use crate::time::{EpochMillis, Week};
use crate::workout::LoggedWorkout;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrainedWeek {
    week: Week,
    workout_count: usize,
    set_count: usize,
}

impl TrainedWeek {
    pub fn new(week: Week) -> TrainedWeek {
        TrainedWeek {
            week,
            workout_count: 0,
            set_count: 0,
        }
    }

    // Every week from the first trained to the last, the ones without training included.
    pub fn all(finished: &[&LoggedWorkout]) -> Vec<TrainedWeek> {
        let mut weeks: BTreeMap<Week, TrainedWeek> = BTreeMap::new();
        for workout in finished {
            let week = Week::holding(workout.workout().started_at());
            let trained = weeks.entry(week).or_insert_with(|| TrainedWeek::new(week));
            trained.workout_count += 1;
            trained.set_count += workout.sets().len();
        }

        let first = weeks.keys().next().copied();
        let last = weeks.keys().next_back().copied();
        let until_last = successors(first, |week| Some(week.next()));
        for week in until_last.take_while(|week| Some(*week) < last) {
            weeks.entry(week).or_insert_with(|| TrainedWeek::new(week));
        }
        weeks.into_values().collect()
    }

    pub fn week(&self) -> Week {
        self.week
    }

    pub fn workout_count(&self) -> usize {
        self.workout_count
    }

    pub fn set_count(&self) -> usize {
        self.set_count
    }
}

// A movement over the whole log: its heaviest set of each workout, and its bests.
#[derive(Clone, Debug, PartialEq)]
pub struct MovementLine {
    movement: MovementId,
    last_trained_at: EpochMillis,
    tops: Vec<Mark>,
    best: Option<Mark>,
    heaviest: Mark,
}

impl MovementLine {
    pub fn new(movement: &MovementId, progress: &Progress) -> Option<MovementLine> {
        let series = progress.series(movement);
        let bests = series.bests()?;

        Some(MovementLine {
            movement: movement.clone(),
            last_trained_at: series.last_trained_at()?,
            tops: series.tops(),
            best: bests.estimate(),
            heaviest: bests.heaviest(),
        })
    }

    pub fn movement(&self) -> &MovementId {
        &self.movement
    }

    pub fn last_trained_at(&self) -> EpochMillis {
        self.last_trained_at
    }

    pub fn tops(&self) -> &[Mark] {
        &self.tops
    }

    pub fn best(&self) -> Option<Mark> {
        self.best
    }

    pub fn heaviest(&self) -> Mark {
        self.heaviest
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Statistics {
    weeks: Vec<TrainedWeek>,
    movements: Vec<MovementLine>,
}

impl Statistics {
    pub fn new(workouts: &[LoggedWorkout]) -> Statistics {
        let finished: Vec<&LoggedWorkout> =
            workouts.iter().filter(|workout| !workout.workout().is_open()).collect();
        let progress = Progress::new(&finished);
        let trained: BTreeSet<&MovementId> = progress
            .workouts()
            .iter()
            .flat_map(|workout| workout.movements())
            .map(MovementFact::movement)
            .collect();

        let mut movements: Vec<MovementLine> = trained
            .into_iter()
            .filter_map(|movement| MovementLine::new(movement, &progress))
            .collect();
        movements.sort_by(|left, right| {
            right
                .last_trained_at
                .cmp(&left.last_trained_at)
                .then_with(|| left.movement.cmp(&right.movement))
        });

        Statistics {
            weeks: TrainedWeek::all(&finished),
            movements,
        }
    }

    // The whole log's weeks, and one movement's line.
    pub fn for_movement(self, movement: &MovementId) -> Statistics {
        let mut movements = self.movements;
        movements.retain(|line| line.movement == *movement);

        Statistics {
            weeks: self.weeks,
            movements,
        }
    }

    pub fn weeks(&self) -> &[TrainedWeek] {
        &self.weeks
    }

    // The one trained most recently first.
    pub fn movements(&self) -> &[MovementLine] {
        &self.movements
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::{SetId, WorkoutId};
    use crate::values::{HeldLoad, Reps};
    use crate::workout::{ClosedBy, Finish, LoggedSet, Workout};

    // A workout with one set of five at 100 kg of each movement.
    fn workout(id: &str, at: EpochMillis, movements: &[&str]) -> LoggedWorkout {
        let id = WorkoutId::new(id).unwrap();
        let sets = movements
            .iter()
            .map(|movement| {
                LoggedSet::new(
                    SetId::new(&format!("{}-{movement}", id.as_str())).unwrap(),
                    id.clone(),
                    MovementId::new(movement).unwrap(),
                    HeldLoad::new(100.0).unwrap(),
                    Reps::new(5).unwrap(),
                    at,
                )
            })
            .collect();
        LoggedWorkout::new(Workout::new(id, at), sets)
    }

    #[test]
    fn statistics_count_each_week_from_the_first_to_the_last_and_leave_an_open_workout_out() {
        let monday = 1_798_416_000_000;
        let week = 7 * 86_400_000;
        let finished = |id: &str, at: u64, movements: &[&str]| {
            let at = EpochMillis::new(at);
            workout(id, at, movements).with_finish(Finish::new(at, Some(ClosedBy::Finish)))
        };
        let workouts = [
            finished("workout-3", monday + 2 * week, &["squat"]),
            finished("workout-1", monday, &["squat", "press"]),
            finished("workout-2", monday + week - 1, &["press", "dip"]),
            workout("workout-4", EpochMillis::new(monday + 4 * week), &["row"]),
        ];

        let statistics = Statistics::new(&workouts);
        let weeks: Vec<(u64, usize, usize)> = statistics
            .weeks()
            .iter()
            .map(|row| {
                (
                    row.week().start().millis(),
                    row.workout_count(),
                    row.set_count(),
                )
            })
            .collect();
        assert_eq!(
            weeks,
            [
                (monday, 2, 4),
                (monday + week, 0, 0),
                (monday + 2 * week, 1, 1)
            ]
        );

        let movements: Vec<(&str, u64, usize)> = statistics
            .movements()
            .iter()
            .map(|line| {
                (
                    line.movement().as_str(),
                    line.last_trained_at().millis(),
                    line.tops().len(),
                )
            })
            .collect();
        assert_eq!(
            movements,
            [
                ("squat", monday + 2 * week, 2),
                ("dip", monday + week - 1, 1),
                ("press", monday + week - 1, 2),
            ]
        );
    }
}

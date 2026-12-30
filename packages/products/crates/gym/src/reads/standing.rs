use std::collections::BTreeMap;

use crate::ids::MovementId;
use crate::reads::progress::{Mark, MovementFact, Progress, WorkoutProgress};
use crate::time::EpochMillis;
use crate::values::HeldLoad;

// What a movement's workouts left to beat: its best estimate, its heaviest set, and the most reps at each load.
#[derive(Clone, Debug, PartialEq)]
pub struct Bests {
    estimate: Option<Mark>,
    is_every_estimate_known: bool,
    heaviest: Mark,
    most_reps: Vec<Mark>,
}

impl Bests {
    pub fn new(at: EpochMillis, fact: &MovementFact) -> Bests {
        Bests {
            estimate: fact.best_estimated().map(|set| Mark::new(at, set)),
            is_every_estimate_known: fact.is_every_estimate_known(),
            heaviest: Mark::new(at, fact.heaviest()),
            most_reps: fact.most_reps().iter().map(|set| Mark::new(at, set)).collect(),
        }
    }

    // Folds in a later workout's. Of equal marks the earlier stands.
    pub fn merge(&mut self, later: Bests) {
        self.is_every_estimate_known &= later.is_every_estimate_known;
        self.estimate = match (self.estimate, later.estimate) {
            (Some(standing), Some(new)) if new.score().compare(&standing.score()).is_gt() => {
                Some(new)
            }
            (Some(standing), _) => Some(standing),
            (None, new) => new,
        };

        if later.heaviest.is_heavier_than(&self.heaviest) {
            self.heaviest = later.heaviest;
        }
        for new in later.most_reps {
            match self.most_reps.iter_mut().find(|standing| standing.load() == new.load()) {
                Some(standing) if new.is_heavier_than(standing) => *standing = new,
                Some(_) => {}
                None => self.most_reps.push(new),
            }
        }
    }

    // None where any estimate is not a number: the rest would mislead.
    pub fn estimate(&self) -> Option<Mark> {
        self.estimate.filter(|_| self.is_every_estimate_known)
    }

    pub fn heaviest(&self) -> Mark {
        self.heaviest
    }

    pub fn most_reps(&self) -> &[Mark] {
        &self.most_reps
    }

    pub fn most_reps_at(&self, load: HeldLoad) -> Option<Mark> {
        self.most_reps.iter().find(|mark| mark.load() == load).copied()
    }
}

// The bests of every movement as they stand after some of the log, which a walk down it adds each workout to.
#[derive(Clone, Debug, PartialEq)]
pub struct Standing(BTreeMap<MovementId, Bests>);

impl Standing {
    pub fn new(progress: &Progress) -> Standing {
        let mut standing = Standing(BTreeMap::new());
        for workout in progress.workouts() {
            standing.add(workout);
        }
        standing
    }

    // The workouts are added oldest first, so the earliest of equal marks stands.
    pub fn add(&mut self, workout: &WorkoutProgress) {
        for fact in workout.movements() {
            let bests = Bests::new(workout.started_at(), fact);
            match self.0.get_mut(fact.movement()) {
                Some(standing) => standing.merge(bests),
                None => {
                    self.0.insert(fact.movement().clone(), bests);
                }
            }
        }
    }

    pub fn bests(&self, movement: &MovementId) -> Option<&Bests> {
        self.0.get(movement)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::{SetId, WorkoutId};
    use crate::values::Reps;
    use crate::workout::{LoggedSet, LoggedWorkout, Workout};

    fn workout(id: &str, at: u64, rows: &[(&str, f64, i64)]) -> WorkoutProgress {
        let id = WorkoutId::new(id).unwrap();
        let at = EpochMillis::new(at);
        let sets = rows
            .iter()
            .enumerate()
            .map(|(place, (movement, kg, reps))| {
                LoggedSet::new(
                    SetId::new(&format!("{}-set-{place}", id.as_str())).unwrap(),
                    id.clone(),
                    MovementId::new(movement).unwrap(),
                    HeldLoad::new(*kg).unwrap(),
                    Reps::new(*reps).unwrap(),
                    at,
                )
            })
            .collect();
        WorkoutProgress::new(&LoggedWorkout::new(Workout::new(id, at), sets))
    }

    fn read(mark: Mark) -> (u64, f64, u32) {
        (mark.at().millis(), mark.load().kg(), mark.reps().count())
    }

    #[test]
    fn the_bests_rise_with_each_workout_that_beats_them_and_the_earliest_of_equals_stands() {
        let mut standing = Standing::new(&Progress::new(&[]));
        let squats = [
            workout(
                "workout-1",
                1,
                &[
                    ("squat", 100.0, 5),
                    ("squat", 100.0, 6),
                    ("squat", 60.0, 12),
                ],
            ),
            workout("workout-2", 2, &[("squat", 100.0, 6), ("squat", 80.0, 10)]),
            workout("workout-3", 3, &[("squat", 60.0, 13), ("squat", 80.0, 9)]),
        ];
        for workout in &squats {
            standing.add(workout);
        }

        let bests = standing.bests(&MovementId::new("squat").unwrap()).unwrap();
        let most_reps: Vec<(u64, f64, u32)> =
            bests.most_reps().iter().map(|mark| read(*mark)).collect();
        assert_eq!(bests.estimate().map(read), Some((1, 100.0, 6)));
        assert_eq!(read(bests.heaviest()), (1, 100.0, 6));
        assert_eq!(most_reps, [(1, 100.0, 6), (3, 60.0, 13), (2, 80.0, 10)]);
    }

    #[test]
    fn one_estimate_past_every_number_leaves_the_movement_without_a_best() {
        let mut standing = Standing::new(&Progress::new(&[]));
        standing.add(&workout("workout-1", 1, &[("squat", 1.7e308, 5)]));
        standing.add(&workout("workout-2", 2, &[("squat", 100.0, 5)]));

        let bests = standing.bests(&MovementId::new("squat").unwrap()).unwrap();
        assert_eq!(bests.estimate(), None);
        assert_eq!(read(bests.heaviest()), (1, 1.7e308, 5));
    }
}

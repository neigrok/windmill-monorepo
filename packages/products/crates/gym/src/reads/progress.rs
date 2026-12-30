use std::collections::BTreeMap;

use crate::ids::{MovementId, SetId, WorkoutId};
use crate::reads::estimate::{Estimate, EstimateScore};
use crate::reads::standing::Bests;
use crate::time::EpochMillis;
use crate::values::{HeldLoad, Kg, Reps};
use crate::workout::{LoggedSet, LoggedWorkout};

#[derive(Clone, Debug, PartialEq)]
pub struct PerformedSet {
    set: SetId,
    load: HeldLoad,
    reps: Reps,
}

impl PerformedSet {
    pub fn new(set: &LoggedSet) -> PerformedSet {
        PerformedSet {
            set: set.id().clone(),
            load: set.load(),
            reps: set.reps(),
        }
    }

    pub fn set(&self) -> &SetId {
        &self.set
    }

    pub fn load(&self) -> HeldLoad {
        self.load
    }

    pub fn reps(&self) -> Reps {
        self.reps
    }

    pub fn estimate(&self) -> Option<Estimate> {
        Estimate::new(self.load, self.reps)
    }

    pub fn score(&self) -> EstimateScore {
        self.estimate().map_or(EstimateScore::NONE, |estimate| estimate.score())
    }

    // By load, then reps, then the lower id.
    pub fn is_heavier_than(&self, other: &PerformedSet) -> bool {
        if self.load != other.load {
            return self.load > other.load;
        }
        if self.reps != other.reps {
            return self.reps > other.reps;
        }

        self.set < other.set
    }

    pub fn heaviest(sets: &[PerformedSet]) -> Option<&PerformedSet> {
        sets.iter().reduce(|top, set| match set.is_heavier_than(top) {
            true => set,
            false => top,
        })
    }
}

// What one workout says of one movement.
#[derive(Clone, Debug, PartialEq)]
pub struct MovementFact {
    movement: MovementId,
    set_count: u32,
    heaviest: PerformedSet,
    most_reps: Vec<PerformedSet>,
    best_estimated: Option<PerformedSet>,
    top_estimate_kg: Option<Kg>,
    is_every_estimate_known: bool,
}

impl MovementFact {
    pub fn new(movement: &MovementId, sets: &[PerformedSet]) -> Option<MovementFact> {
        let heaviest = PerformedSet::heaviest(sets)?.clone();

        let mut most_reps: Vec<PerformedSet> = Vec::new();
        for set in sets {
            match most_reps.iter_mut().find(|top| top.load == set.load) {
                Some(top) if set.is_heavier_than(top) => *top = set.clone(),
                Some(_) => {}
                None => most_reps.push(set.clone()),
            }
        }

        let best_estimated =
            sets.iter().filter(|set| set.estimate().is_some()).reduce(|best, set| {
                let ranked = set.score().compare(&best.score());
                match ranked.then_with(|| best.set.cmp(&set.set)).is_gt() {
                    true => set,
                    false => best,
                }
            });

        Some(MovementFact {
            movement: movement.clone(),
            set_count: sets.len() as u32,
            heaviest,
            most_reps,
            best_estimated: best_estimated.cloned(),
            top_estimate_kg: sets
                .iter()
                .filter_map(PerformedSet::estimate)
                .filter_map(|estimate| estimate.kg())
                .reduce(f64::max)
                .map(Kg::new),
            is_every_estimate_known: sets
                .iter()
                .filter_map(PerformedSet::estimate)
                .all(|estimate| estimate.kg().is_some()),
        })
    }

    pub fn movement(&self) -> &MovementId {
        &self.movement
    }

    pub fn set_count(&self) -> u32 {
        self.set_count
    }

    pub fn heaviest(&self) -> &PerformedSet {
        &self.heaviest
    }

    // At each load, the set of the most reps.
    pub fn most_reps(&self) -> &[PerformedSet] {
        &self.most_reps
    }

    // The most reps under no load at all, which no estimate and no heaviest set tells apart.
    pub fn most_reps_unloaded(&self) -> Option<&PerformedSet> {
        self.most_reps.iter().find(|set| set.load == HeldLoad::ZERO)
    }

    // The set whose estimate ranks first, whether or not that estimate is a number.
    pub fn best_estimated(&self) -> Option<&PerformedSet> {
        self.best_estimated.as_ref()
    }

    // Whether its best estimate beats the other's as it is worked out, which the log may state alike.
    pub fn ranks_above(&self, other: &MovementFact) -> bool {
        let score = |fact: &MovementFact| {
            fact.best_estimated().map_or(EstimateScore::NONE, PerformedSet::score)
        };

        score(self).compare(&score(other)).is_gt()
    }

    // The highest number among its estimates. Two sets can rank the same where one's number is a hair higher.
    pub fn top_estimate_kg(&self) -> Option<f64> {
        self.top_estimate_kg.map(Kg::get)
    }

    pub fn is_every_estimate_known(&self) -> bool {
        self.is_every_estimate_known
    }
}

// A finished workout's facts, one a movement in the order of their ids.
#[derive(Clone, Debug, PartialEq)]
pub struct WorkoutProgress {
    workout: WorkoutId,
    started_at: EpochMillis,
    movements: Vec<MovementFact>,
}

impl WorkoutProgress {
    pub fn new(workout: &LoggedWorkout) -> WorkoutProgress {
        let mut performed: BTreeMap<&MovementId, Vec<PerformedSet>> = BTreeMap::new();
        for set in workout.sets() {
            performed.entry(set.movement()).or_default().push(PerformedSet::new(set));
        }

        WorkoutProgress {
            workout: workout.id().clone(),
            started_at: workout.workout().started_at(),
            movements: performed
                .into_iter()
                .filter_map(|(movement, sets)| MovementFact::new(movement, &sets))
                .collect(),
        }
    }

    pub fn workout(&self) -> &WorkoutId {
        &self.workout
    }

    pub fn started_at(&self) -> EpochMillis {
        self.started_at
    }

    // In the order of the movements' ids.
    pub fn movements(&self) -> &[MovementFact] {
        &self.movements
    }

    // The movement whose heaviest set is the workout's.
    pub fn heaviest(&self) -> Option<&MovementFact> {
        let facts = self.movements.iter();
        facts.reduce(
            |top, fact| match fact.heaviest.is_heavier_than(&top.heaviest) {
                true => fact,
                false => top,
            },
        )
    }

    // The highest estimate any of its sets earned, and none where one of them is not a number.
    pub fn top_estimate_kg(&self) -> Option<f64> {
        if !self.movements.iter().all(MovementFact::is_every_estimate_known) {
            return None;
        }

        self.movements.iter().filter_map(MovementFact::top_estimate_kg).reduce(f64::max)
    }
}

// Every finished workout that holds a set, oldest first.
#[derive(Clone, Debug, PartialEq)]
pub struct Progress(Vec<WorkoutProgress>);

impl Progress {
    pub fn new(workouts: &[&LoggedWorkout]) -> Progress {
        let mut finished: Vec<WorkoutProgress> = workouts
            .iter()
            .filter(|workout| !workout.workout().is_open() && !workout.sets().is_empty())
            .map(|workout| WorkoutProgress::new(workout))
            .collect();
        order::sort_by(&mut finished, |left, right| {
            left.started_at.cmp(&right.started_at).then_with(|| left.workout.cmp(&right.workout))
        });

        Progress(finished)
    }

    pub fn workouts(&self) -> &[WorkoutProgress] {
        &self.0
    }

    pub fn series(&self, movement: &MovementId) -> MovementSeries<'_> {
        let points = self
            .0
            .iter()
            .flat_map(|workout| {
                workout.movements().iter().map(|fact| MovementPoint::new(workout, fact))
            })
            .filter(|point| point.fact().movement() == movement)
            .collect();

        MovementSeries::new(points)
    }
}

// A set of a movement as a list or a chart shows it, dated by its workout's start.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mark {
    at: EpochMillis,
    load: HeldLoad,
    reps: Reps,
}

impl Mark {
    pub fn new(at: EpochMillis, set: &PerformedSet) -> Mark {
        Mark {
            at,
            load: set.load(),
            reps: set.reps(),
        }
    }

    pub fn at(&self) -> EpochMillis {
        self.at
    }

    pub fn load(&self) -> HeldLoad {
        self.load
    }

    pub fn reps(&self) -> Reps {
        self.reps
    }

    pub fn estimate_kg(&self) -> Option<f64> {
        Estimate::new(self.load, self.reps).and_then(|estimate| estimate.kg())
    }

    // As the log states it, by which one estimate beats another.
    pub fn stated_kg(&self) -> Option<f64> {
        self.estimate_kg().map(Estimate::stated)
    }

    pub fn score(&self) -> EstimateScore {
        Estimate::new(self.load, self.reps).map_or(EstimateScore::NONE, |estimate| estimate.score())
    }

    // By load, then reps.
    pub fn is_heavier_than(&self, other: &Mark) -> bool {
        if self.load != other.load {
            return self.load > other.load;
        }

        self.reps > other.reps
    }
}

// What one workout says of the movement, dated by its start.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MovementPoint<'a> {
    workout: &'a WorkoutProgress,
    fact: &'a MovementFact,
}

impl<'a> MovementPoint<'a> {
    pub fn new(workout: &'a WorkoutProgress, fact: &'a MovementFact) -> MovementPoint<'a> {
        MovementPoint { workout, fact }
    }

    pub fn workout(&self) -> &'a WorkoutId {
        self.workout.workout()
    }

    pub fn at(&self) -> EpochMillis {
        self.workout.started_at()
    }

    pub fn fact(&self) -> &'a MovementFact {
        self.fact
    }

    pub fn heaviest(&self) -> Mark {
        Mark::new(self.at(), self.fact.heaviest())
    }

    // The set its estimate rests on.
    pub fn estimated(&self) -> Option<Mark> {
        self.fact.best_estimated().map(|set| Mark::new(self.at(), set))
    }
}

// One movement through every finished workout that holds it, oldest first.
#[derive(Clone, Debug, PartialEq)]
pub struct MovementSeries<'a> {
    points: Vec<MovementPoint<'a>>,
}

impl<'a> MovementSeries<'a> {
    pub fn new(points: Vec<MovementPoint<'a>>) -> MovementSeries<'a> {
        MovementSeries { points }
    }

    pub fn points(&self) -> &[MovementPoint<'a>] {
        &self.points
    }

    pub fn workout_count(&self) -> usize {
        self.points.len()
    }

    pub fn last_trained_at(&self) -> Option<EpochMillis> {
        self.points.last().map(MovementPoint::at)
    }

    // The heaviest set of each workout.
    pub fn tops(&self) -> Vec<Mark> {
        self.points.iter().map(MovementPoint::heaviest).collect()
    }

    // The workouts that have an estimate. None, where any estimate is not a number: the rest would mislead.
    pub fn estimated_points(&self) -> Vec<MovementPoint<'a>> {
        if !self.points.iter().all(|point| point.fact().is_every_estimate_known()) {
            return vec![];
        }

        self.points.iter().filter(|point| point.estimated().is_some()).copied().collect()
    }

    // The set each of their estimates rests on.
    pub fn estimated(&self) -> Vec<Mark> {
        self.estimated_points().iter().filter_map(MovementPoint::estimated).collect()
    }

    // Absent where no workout holds the movement.
    pub fn bests(&self) -> Option<Bests> {
        let mut points = self.points.iter().map(|point| Bests::new(point.at(), point.fact()));
        let first = points.next()?;

        Some(points.fold(first, |mut bests, later| {
            bests.merge(later);
            bests
        }))
    }

    // The workout whose estimate ranks first, the earliest of equal ones.
    pub fn best_point(&self) -> Option<MovementPoint<'a>> {
        self.estimated_points().into_iter().reduce(|best, point| {
            match point.fact().ranks_above(best.fact()) {
                true => point,
                false => best,
            }
        })
    }

    // The workout of the heaviest set, the earliest of equal ones.
    pub fn heaviest_point(&self) -> Option<MovementPoint<'a>> {
        self.points.iter().copied().reduce(|top, point| {
            match point.heaviest().is_heavier_than(&top.heaviest()) {
                true => point,
                false => top,
            }
        })
    }

    // The baseline, then each workout whose estimate beat every one before it as the log states them.
    pub fn ladder_points(&self) -> Vec<MovementPoint<'a>> {
        let stated =
            |point: &MovementPoint<'a>| point.estimated().and_then(|mark| mark.stated_kg());

        let mut steps: Vec<MovementPoint<'a>> = Vec::new();
        for point in self.estimated_points() {
            if stated(&point) > steps.last().and_then(stated) {
                steps.push(point);
            }
        }
        steps
    }

    pub fn ladder(&self) -> Vec<Mark> {
        self.ladder_points().iter().filter_map(MovementPoint::estimated).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workout::Workout;

    #[test]
    fn a_workout_s_top_estimate_is_its_highest_number_even_where_another_set_ranks_the_same() {
        let at = EpochMillis::new(1_800_000_000_000);
        let set = |id: &str, kg: f64, reps: i64| {
            LoggedSet::new(
                SetId::new(id).unwrap(),
                WorkoutId::new("workout-1").unwrap(),
                MovementId::new("squat").unwrap(),
                HeldLoad::new(kg).unwrap(),
                Reps::new(reps).unwrap(),
                at,
            )
        };
        let workout = LoggedWorkout::new(
            Workout::new(WorkoutId::new("workout-1").unwrap(), at),
            vec![set("set-0001", 74.25, 4), set("set-0002", 76.5, 3)],
        );

        let progress = WorkoutProgress::new(&workout);
        let ranked_first = progress.movements()[0].best_estimated().unwrap();
        assert_eq!(ranked_first.set().as_str(), "set-0001");

        let top = progress.top_estimate_kg().unwrap();
        assert_eq!(top, 84.15);
        assert_eq!(Estimate::stated(top), 84.2);
    }
}

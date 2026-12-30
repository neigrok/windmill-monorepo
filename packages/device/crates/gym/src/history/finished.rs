use product_gym::ids::{MovementId, WorkoutId};
use product_gym::movement::Movement;
use product_gym::plan::{PlanEntry, SetTarget};
use product_gym::values::HeldLoad;
use product_gym::workout::{LoggedSet, NotedSet, Workout};

use crate::history::past::{History, PastWorkout};

// How a set missed what its plan asked. A load that differs says more than reps that do.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum OffPlan {
    LoadOver { kg: f64 },
    LoadUnder { kg: f64 },
    RepsShort { reps: u32 },
}

impl OffPlan {
    // None where it is as it was asked, or better by its reps alone.
    pub fn new(set: &LoggedSet, target: &SetTarget) -> Option<OffPlan> {
        if let Some(asked) = target.load().filter(|load| *load != HeldLoad::ZERO) {
            let over = ((set.load().kg() - asked.kg()) * 100.0).round() / 100.0;
            if over > 0.0 {
                return Some(OffPlan::LoadOver { kg: over });
            }
            if over < 0.0 {
                return Some(OffPlan::LoadUnder { kg: -over });
            }
        }

        let asked = target.reps()?.count();
        let short = asked.saturating_sub(set.reps().count());
        (short > 0).then_some(OffPlan::RepsShort { reps: short })
    }
}

// What the plan of a workout had for a movement of it.
#[derive(Clone, Debug, PartialEq)]
pub enum Planned {
    // The workout followed no plan, or one that asks for the movement twice, which no set can be held to.
    Untold,
    NotInPlan,
    Line(PlanEntry),
}

impl Planned {
    pub fn new(workout: &Workout, movement: &MovementId) -> Planned {
        let Some(plan) = workout.plan() else {
            return Planned::Untold;
        };

        let own = plan.entries().iter().filter(|line| line.movement() == movement);
        match own.collect::<Vec<&PlanEntry>>().as_slice() {
            [] => Planned::NotInPlan,
            [line] => Planned::Line((*line).clone()),
            [_, _, ..] => Planned::Untold,
        }
    }

    // What it asked of the set at a place counted from none.
    fn target(&self, place: usize) -> Option<&SetTarget> {
        match self {
            Planned::Line(line) => line.targets().sets()?.get(place),
            Planned::Untold | Planned::NotInPlan => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct FinishedSet {
    pub noted: NotedSet,
    pub off_plan: Option<OffPlan>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FinishedMovement {
    pub id: MovementId,
    // None where the gym no longer has it.
    pub movement: Option<Movement>,
    pub planned: Planned,
    // In the order they were done.
    pub sets: Vec<FinishedSet>,
}

impl FinishedMovement {
    pub fn new(history: &History, past: &PastWorkout, id: &MovementId) -> FinishedMovement {
        let planned = Planned::new(past.noted().workout(), id);
        let own_sets = past.noted().movement_sets(id).into_iter().enumerate();
        let sets = own_sets.map(|(place, noted)| FinishedSet {
            noted: noted.clone(),
            off_plan: planned.target(place).and_then(|target| OffPlan::new(noted.set(), target)),
        });

        FinishedMovement {
            id: id.clone(),
            movement: history.catalogue().find(id).cloned(),
            sets: sets.collect(),
            planned,
        }
    }
}

// A workout of the log with everything in it.
#[derive(Clone, Debug, PartialEq)]
pub struct FinishedWorkout<'h> {
    past: &'h PastWorkout,
    movements: Vec<FinishedMovement>,
    volume_kg: Option<f64>,
    closed_itself: bool,
}

impl<'h> FinishedWorkout<'h> {
    // None where it is open yet, or no longer there.
    pub fn new(history: &'h History, id: &WorkoutId) -> Option<FinishedWorkout<'h>> {
        let past = history.workout(id)?;
        let logged = past.noted().logged();
        let movements = logged.movements().into_iter();

        Some(FinishedWorkout {
            past,
            movements: movements
                .map(|movement| FinishedMovement::new(history, past, movement))
                .collect(),
            volume_kg: history.catalogue().volume_kg(logged.sets()),
            closed_itself: logged.closed_itself(),
        })
    }

    pub fn past(&self) -> &'h PastWorkout {
        self.past
    }

    // In the order they were begun.
    pub fn movements(&self) -> &[FinishedMovement] {
        &self.movements
    }

    // None where a set of it cannot be weighed.
    pub fn volume_kg(&self) -> Option<f64> {
        self.volume_kg
    }

    // Whether nobody finished it.
    pub fn closed_itself(&self) -> bool {
        self.closed_itself
    }
}

#[cfg(test)]
mod tests {
    use product_gym::plan::Targets;
    use product_gym::values::TargetReps;

    use super::*;
    use crate::history::samples::SampleLog;

    #[test]
    fn a_set_is_held_to_the_place_it_has_in_the_plan() {
        let target = |reps: i64, kg: Option<f64>| {
            let load = kg.map(|kg| HeldLoad::new(kg).unwrap());
            SetTarget::new(Some(TargetReps::new(reps).unwrap()), load)
        };
        let line = |movement: &str, sets: Vec<SetTarget>| {
            let movement = MovementId::new(movement).unwrap();
            PlanEntry::new(movement, Targets::new(Some(sets), None))
        };
        let squats = [100.0, 100.0, 100.0, 100.0].map(|kg| target(5, Some(kg)));
        let lines = vec![
            line("back-squat", squats.to_vec()),
            line("chin-up", vec![target(8, None), target(8, Some(0.0))]),
        ];

        let log = SampleLog::new().with_planned(
            "2027-01-15T10:00:00Z",
            lines,
            &[
                ("back-squat", 100.0, 6),
                ("chin-up", 0.0, 8),
                ("back-squat", 102.5, 3),
                ("back-squat", 97.55, 5),
                ("chin-up", 10.0, 2),
                ("back-squat", 100.0, 4),
                ("back-squat", 60.0, 1),
                ("dip", 0.0, 5),
            ],
        );
        let history = log.history("2027-01-15T18:00:00Z");
        let id = history.workouts()[0].id().clone();
        let finished = FinishedWorkout::new(&history, &id).unwrap();

        let told: Vec<(&str, bool, Vec<Option<OffPlan>>)> = finished
            .movements()
            .iter()
            .map(|movement| {
                let off_plan = movement.sets.iter().map(|set| set.off_plan).collect();
                let is_planned = movement.planned != Planned::NotInPlan;
                (movement.id.as_str(), is_planned, off_plan)
            })
            .collect();
        let squats = vec![
            None,
            Some(OffPlan::LoadOver { kg: 2.5 }),
            Some(OffPlan::LoadUnder { kg: 2.45 }),
            Some(OffPlan::RepsShort { reps: 1 }),
            None,
        ];
        assert_eq!(
            told,
            [
                ("back-squat", true, squats),
                (
                    "chin-up",
                    true,
                    vec![None, Some(OffPlan::RepsShort { reps: 6 })]
                ),
                ("dip", false, vec![None]),
            ]
        );
        assert_eq!(finished.volume_kg(), Some(1_875.25));
        assert_eq!(finished.past().span().whole_minutes(), 60);
    }
}

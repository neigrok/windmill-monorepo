use device_kit::draft::Draft;
use product_gym::errors::RecordRef;
use product_gym::ids::{MovementId, WorkoutId};
use product_gym::plan::{Plan, PlanEntry, Targets};
use product_gym::plan_edit::{PlanEdit, PlanEditRefusal};

use crate::catalogue::Catalogue;
use crate::errors::{DraftError, ReadError, Refused};
use crate::workout::held_workout::HeldWorkout;
use crate::workout::plan::PlanChange;
use crate::workout::rack_set::RackSet;
use crate::workout::walk::Walk;

// What a person changes of a workout while they are in it. What they change of a line is over that line as they saw it.
#[derive(Clone, Debug, PartialEq)]
pub enum WorkoutEdit {
    // What the line asks from now on.
    Retarget {
        seen: PlanEntry,
        targets: Targets,
    },
    // Another movement in the line's place, which is asked what the line was left asking.
    Swap {
        seen: PlanEntry,
        targets: Targets,
        with: MovementId,
    },
    Add(MovementId),
    Remove(MovementId),
    // To a place in the walk counted from none.
    Move {
        movement: MovementId,
        to: usize,
    },
    // Where the person is in the walk, none for where they were, whether they have hidden the workout, and the set that waits there as they have changed it.
    StandAt {
        movement: Option<MovementId>,
        is_hidden: bool,
        dialled: Option<RackSet>,
    },
}

impl WorkoutEdit {
    // Where the workout follows a plan, a movement comes and goes in the plan and in the walk together.
    pub fn draft(
        &self,
        workout: &HeldWorkout,
        catalogue: &Catalogue,
        held: &Walk,
    ) -> Result<Option<Draft>, DraftError> {
        PlanChange::refuse_closed(workout)?;

        let id = workout.id();
        let drawn = workout.drawn();
        let shown = held.clone().beside(&drawn);
        let takes_load = |set: &RackSet| catalogue.refuse_load(set.movement(), set.load()).is_ok();
        let is_loggable = |set: &RackSet| set.waits(&drawn) && takes_load(set);
        let walk = self.walked(shown.clone(), is_loggable)?;
        if self.is_of_walk() {
            let is_moved = walk != shown;
            return Ok(is_moved.then(|| WorkoutEdit::kept(Draft::new(), id, &walk)));
        }

        let standing = workout.standing();
        let Some(plan) = standing.plan().map_err(ReadError::from)? else {
            self.refuse_unplanned(&shown, workout, catalogue)?;
            return Ok(Some(WorkoutEdit::kept(Draft::new(), id, &walk)));
        };

        let edits = self.plan_edits(id, plan)?;
        let change = PlanChange::new(Some(plan.clone()), edits);
        let draft = change.draft(workout, catalogue)?;
        let walk = walk.keeping_start(standing.workout());
        Ok(draft.map(|draft| WorkoutEdit::kept(draft, id, &walk)))
    }

    pub fn kept(draft: Draft, workout: &WorkoutId, walk: &Walk) -> Draft {
        draft.with_device_row(&Walk::key(workout), Some(walk.written()))
    }

    // Whether it leaves the plan alone.
    fn is_of_walk(&self) -> bool {
        match self {
            WorkoutEdit::Move { .. } | WorkoutEdit::StandAt { .. } => true,
            WorkoutEdit::Retarget { .. }
            | WorkoutEdit::Swap { .. }
            | WorkoutEdit::Add(_)
            | WorkoutEdit::Remove(_) => false,
        }
    }

    // Numbers that could not be logged as they stand are no ones to offer, so the set keeps none.
    fn walked(&self, walk: Walk, is_loggable: impl Fn(&RackSet) -> bool) -> Result<Walk, Refused> {
        match self {
            WorkoutEdit::Retarget { .. } => Ok(walk),
            WorkoutEdit::Swap { seen, with, .. } => Ok(walk.swapping(seen.movement(), with)),
            WorkoutEdit::Add(movement) => Ok(walk.adding(movement)),
            WorkoutEdit::Remove(movement) => Ok(walk.removing(movement)),
            WorkoutEdit::Move { movement, to } => walk.moving(movement, *to),
            WorkoutEdit::StandAt {
                movement,
                is_hidden,
                dialled,
            } => {
                let dialled = dialled.clone().filter(is_loggable);

                Ok(walk.standing_at(movement.as_ref(), *is_hidden)?.dialling(dialled))
            }
        }
    }

    fn plan_edits(&self, workout: &WorkoutId, plan: &Plan) -> Result<Vec<PlanEdit>, Refused> {
        let lines = || plan.entries().iter().enumerate();
        // The first line of a movement is the one that is shown. It is stale where anything leads from what it asks to what was seen.
        let line = |seen: &PlanEntry| {
            let found = lines().find(|(_, line)| line.movement() == seen.movement());
            let standing = found.filter(|(line, held)| {
                PlanEdit::retargeted(*line, held.targets(), seen.targets()).is_empty()
            });
            let stale = Refused::Stale(RecordRef::Workout(workout.clone()));
            standing.map(|(line, _)| line).ok_or(stale)
        };

        Ok(match self {
            WorkoutEdit::Retarget { seen, targets } => {
                PlanEdit::retargeted(line(seen)?, seen.targets(), targets)
            }
            WorkoutEdit::Swap {
                seen,
                targets,
                with,
            } => {
                let line = line(seen)?;
                let mut edits = PlanEdit::retargeted(line, seen.targets(), targets);
                edits.push(PlanEdit::Swap {
                    line,
                    movement: with.clone(),
                });
                edits
            }
            WorkoutEdit::Add(movement) => vec![PlanEdit::AddMovement(movement.clone())],
            WorkoutEdit::Remove(movement) => {
                let own = lines().rev().filter(|(_, line)| line.movement() == movement);
                let edits: Vec<PlanEdit> =
                    own.map(|(line, _)| PlanEdit::RemoveMovement { line }).collect();
                if edits.is_empty() {
                    return Err(Refused::NotInWorkout(movement.clone()));
                }
                edits
            }
            WorkoutEdit::Move { .. } | WorkoutEdit::StandAt { .. } => vec![],
        })
    }

    // The rules a plan would hold it to, for a workout that follows none and keeps its movements in the walk alone.
    fn refuse_unplanned(
        &self,
        shown: &Walk,
        workout: &HeldWorkout,
        catalogue: &Catalogue,
    ) -> Result<(), Refused> {
        let (removed, added) = match self {
            WorkoutEdit::Swap { seen, with, .. } => (Some(seen.movement()), Some(with)),
            WorkoutEdit::Add(movement) => (None, Some(movement)),
            WorkoutEdit::Remove(movement) => (Some(movement), None),
            WorkoutEdit::Retarget { .. } => return Err(Refused::PlanAbsent),
            WorkoutEdit::Move { .. } | WorkoutEdit::StandAt { .. } => return Ok(()),
        };

        if let Some(movement) = removed {
            if !shown.holds(movement) {
                return Err(Refused::NotInWorkout(movement.clone()));
            }
            if workout.sets().any(|set| set.movement() == movement) {
                let logged = PlanEditRefusal::Logged(movement.clone());
                return Err(Refused::PlanEdit(logged));
            }
        }
        if let Some(movement) = added {
            if catalogue.find(movement).is_none() {
                return Err(Refused::UnknownMovement(movement.clone()));
            }
            if shown.holds(movement) {
                let repeated = PlanEditRefusal::Repeated { edit: 0 };
                return Err(Refused::PlanEdit(repeated));
            }
        }
        Ok(())
    }
}

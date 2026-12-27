use device_kit::draft::Draft;
use product_gym::ids::{MovementId, WorkoutId};
use product_gym::plan::{Plan, SetTarget};
use product_gym::plan_edit::{PlanEdit, PlanEditRefusal};
use product_gym::values::RestSeconds;

use crate::catalogue::Catalogue;
use crate::errors::{DraftError, ReadError, Refused};
use crate::workout::log::HeldLog;
use crate::workout::plan::PlanChange;
use crate::workout::walk::Walk;

// What a person changes of a workout while they are in it, each by its movement.
#[derive(Clone, Debug, PartialEq)]
pub enum WorkoutEdit {
    // The sets the movement asks from now on, or none for a line the lifter fills.
    SetTargets {
        movement: MovementId,
        sets: Vec<SetTarget>,
    },
    // None gives the movement back to the person's own rest.
    SetRest {
        movement: MovementId,
        rest: Option<RestSeconds>,
    },
    Swap {
        movement: MovementId,
        with: MovementId,
    },
    Add(MovementId),
    Remove(MovementId),
    Reorder(Vec<MovementId>),
    // The movement the person goes to.
    Select(MovementId),
}

impl WorkoutEdit {
    // Over the plan the person saw. Where the workout follows a plan, a movement comes and goes in the plan and in the walk together.
    pub fn draft(
        &self,
        workout: &WorkoutId,
        seen: Option<&Plan>,
        log: &HeldLog,
        catalogue: &Catalogue,
        held: &Walk,
    ) -> Result<Option<Draft>, DraftError> {
        let standing = log.standing(workout)?;
        let logged = log.stored().logged(standing.workout());
        PlanChange::refuse_closed(&logged, log)?;

        let shown = held.clone().beside(&log.drawn().logged(standing.workout()));
        let walk = self.walked(shown.clone())?;
        let edits = self.plan_edits(seen)?;
        if edits.is_empty() {
            let is_moved = walk != shown;
            return Ok(is_moved.then(|| WorkoutEdit::kept(Draft::new(), workout, &walk)));
        }

        if standing.plan().map_err(ReadError::from)?.is_none() {
            self.refuse_unplanned(&shown, log, workout, catalogue)?;
            return Ok(Some(WorkoutEdit::kept(Draft::new(), workout, &walk)));
        }

        let change = PlanChange::new(workout.clone(), seen.cloned(), edits);
        let draft = change.draft(log, catalogue)?;
        let walk = walk.keeping_start(standing.workout());
        Ok(draft.map(|draft| WorkoutEdit::kept(draft, workout, &walk)))
    }

    pub fn kept(draft: Draft, workout: &WorkoutId, walk: &Walk) -> Draft {
        draft.with_device_row(&Walk::key(workout), Some(walk.written()))
    }

    fn walked(&self, walk: Walk) -> Result<Walk, Refused> {
        match self {
            WorkoutEdit::SetTargets { .. } | WorkoutEdit::SetRest { .. } => Ok(walk),
            WorkoutEdit::Swap { movement, with } => Ok(walk.swapping(movement, with)),
            WorkoutEdit::Add(movement) => Ok(walk.adding(movement)),
            WorkoutEdit::Remove(movement) => Ok(walk.removing(movement)),
            WorkoutEdit::Reorder(order) => walk.reordered(order),
            WorkoutEdit::Select(movement) => walk.selecting(movement),
        }
    }

    // What it changes in the plan, over the lines the person saw. A movement no line asks for has none to change.
    fn plan_edits(&self, seen: Option<&Plan>) -> Result<Vec<PlanEdit>, Refused> {
        let lines = seen.map(Plan::entries).unwrap_or_default();
        let line = |movement: &MovementId| {
            let line = lines.iter().position(|line| line.movement() == movement);
            match (line, seen) {
                (Some(line), _) => Ok(line),
                (None, Some(_)) => Err(Refused::NotInPlan(movement.clone())),
                (None, None) => Ok(0),
            }
        };

        Ok(match self {
            WorkoutEdit::SetTargets { movement, sets } => {
                let line = line(movement)?;
                let Some(held) = lines.get(line) else {
                    return Err(Refused::PlanAbsent);
                };
                PlanEdit::retargeted(line, held.targets(), sets)
            }
            WorkoutEdit::SetRest { movement, rest } => vec![PlanEdit::SetRest {
                line: line(movement)?,
                rest: *rest,
            }],
            WorkoutEdit::Swap { movement, with } => vec![PlanEdit::Swap {
                line: line(movement)?,
                movement: with.clone(),
            }],
            WorkoutEdit::Add(movement) => vec![PlanEdit::AddMovement(movement.clone())],
            WorkoutEdit::Remove(movement) => vec![PlanEdit::RemoveMovement {
                line: line(movement)?,
            }],
            WorkoutEdit::Reorder(_) | WorkoutEdit::Select(_) => vec![],
        })
    }

    // The rules a plan would hold it to, for a workout that follows none and keeps its movements in the walk alone.
    fn refuse_unplanned(
        &self,
        shown: &Walk,
        log: &HeldLog,
        workout: &WorkoutId,
        catalogue: &Catalogue,
    ) -> Result<(), Refused> {
        let (removed, added) = match self {
            WorkoutEdit::Swap { movement, with } => (Some(movement), Some(with)),
            WorkoutEdit::Add(movement) => (None, Some(movement)),
            WorkoutEdit::Remove(movement) => (Some(movement), None),
            WorkoutEdit::SetTargets { .. } | WorkoutEdit::SetRest { .. } => {
                return Err(Refused::PlanAbsent);
            }
            WorkoutEdit::Reorder(_) | WorkoutEdit::Select(_) => return Ok(()),
        };

        if let Some(movement) = removed {
            if !shown.holds(movement) {
                return Err(Refused::NotInWorkout(movement.clone()));
            }
            if log.sets(workout).any(|set| set.movement() == movement) {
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

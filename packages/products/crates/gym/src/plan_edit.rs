use std::collections::BTreeSet;

use crate::ids::MovementId;
use crate::movement::Movement;
use crate::plan::{Plan, PlanEntry, SetTarget, Targets};
use crate::proposal::WorkoutProposal;
use crate::values::{HeldLoad, RestSeconds};

// One thing a lifter changes in the plan of the workout they are in. Lines and sets are counted from none, as the edits before it left them.
#[derive(Clone, Debug, PartialEq)]
pub enum PlanEdit {
    Retarget {
        line: usize,
        set: usize,
        target: SetTarget,
    },
    // Asked as the set before it.
    AddSet {
        line: usize,
    },
    RemoveSet {
        line: usize,
        set: usize,
    },
    Swap {
        line: usize,
        movement: MovementId,
    },
    AddMovement(MovementId),
    RemoveMovement {
        line: usize,
    },
    // None gives the movement back to the lifter's own rest.
    SetRest {
        line: usize,
        rest: Option<RestSeconds>,
    },
}

impl PlanEdit {
    // The edits that leave a line asking what it is given, its sets and its rest.
    pub fn retargeted(line: usize, held: &Targets, asked: &Targets) -> Vec<PlanEdit> {
        let rested = (held.rest() != asked.rest()).then(|| PlanEdit::SetRest {
            line,
            rest: asked.rest(),
        });

        let held = held.sets().unwrap_or_default();
        let sets = asked.sets().unwrap_or_default();
        let is_asked = |set: usize| held.get(set) == sets.get(set);

        let added = (held.len()..sets.len()).map(|_| PlanEdit::AddSet { line });
        let removed = (sets.len()..held.len()).rev().map(|set| PlanEdit::RemoveSet { line, set });
        let targets = sets.iter().enumerate().filter(|(set, _)| !is_asked(*set));
        let retargeted = targets.map(|(set, target)| PlanEdit::Retarget {
            line,
            set,
            target: *target,
        });

        added.chain(removed).chain(retargeted).chain(rested).collect()
    }

    fn line(&self) -> Option<usize> {
        match self {
            PlanEdit::Retarget { line, .. }
            | PlanEdit::AddSet { line }
            | PlanEdit::RemoveSet { line, .. }
            | PlanEdit::Swap { line, .. }
            | PlanEdit::RemoveMovement { line }
            | PlanEdit::SetRest { line, .. } => Some(*line),
            PlanEdit::AddMovement(_) => None,
        }
    }

    fn set(&self) -> Option<usize> {
        match self {
            PlanEdit::Retarget { set, .. } | PlanEdit::RemoveSet { set, .. } => Some(*set),
            PlanEdit::AddSet { .. }
            | PlanEdit::Swap { .. }
            | PlanEdit::AddMovement(_)
            | PlanEdit::RemoveMovement { .. }
            | PlanEdit::SetRest { .. } => None,
        }
    }

    // The movement it brings into the plan.
    fn movement(&self) -> Option<&MovementId> {
        match self {
            PlanEdit::Swap { movement, .. } | PlanEdit::AddMovement(movement) => Some(movement),
            PlanEdit::Retarget { .. }
            | PlanEdit::AddSet { .. }
            | PlanEdit::RemoveSet { .. }
            | PlanEdit::RemoveMovement { .. }
            | PlanEdit::SetRest { .. } => None,
        }
    }
}

// Why the edits leave the plan as it was, every one of them. An edit is counted from none, a line as they would have left it.
#[derive(Clone, Debug, PartialEq)]
pub enum PlanEditRefusal {
    OutOfPlan { edit: usize },
    // Its line stands as it was lifted.
    Logged(MovementId),
    UnknownMovement(MovementId),
    // The plan asks for the movement already.
    Repeated { edit: usize },
    SetCount { line: usize },
    LoadBound { line: usize, set: usize },
    LineCount,
}

// The plan of an open workout under a lifter's edits, beside the movements that have a set logged.
#[derive(Debug)]
pub struct PlanRevision<'a> {
    held: &'a Plan,
    lines: Vec<PlanEntry>,
    logged: &'a BTreeSet<MovementId>,
    movements: &'a [Movement],
}

impl<'a> PlanRevision<'a> {
    pub fn new(
        held: &'a Plan,
        logged: &'a BTreeSet<MovementId>,
        movements: &'a [Movement],
    ) -> PlanRevision<'a> {
        PlanRevision {
            held,
            lines: held.entries().to_vec(),
            logged,
            movements,
        }
    }

    // The plan the edits make, one after another. A line none of them touched stands as it was frozen, whatever the bounds say of it today.
    pub fn run(mut self, edits: &[PlanEdit]) -> Result<Plan, PlanEditRefusal> {
        for (place, edit) in edits.iter().enumerate() {
            self.refuse(place, edit)?;
            self.apply(edit);
        }

        self.refuse_bounds()?;
        Ok(self.held.with_entries(self.lines))
    }

    fn refuse(&self, place: usize, edit: &PlanEdit) -> Result<(), PlanEditRefusal> {
        if let Some(line) = edit.line() {
            let Some(entry) = self.lines.get(line) else {
                return Err(PlanEditRefusal::OutOfPlan { edit: place });
            };
            let sets = entry.targets().sets().unwrap_or_default();
            if edit.set().is_some_and(|set| set >= sets.len()) {
                return Err(PlanEditRefusal::OutOfPlan { edit: place });
            }
            if self.logged.contains(entry.movement()) {
                return Err(PlanEditRefusal::Logged(entry.movement().clone()));
            }
        }

        let Some(movement) = edit.movement() else {
            return Ok(());
        };
        if self.find(movement).is_none() {
            return Err(PlanEditRefusal::UnknownMovement(movement.clone()));
        }
        if self.lines.iter().any(|line| line.movement() == movement) {
            return Err(PlanEditRefusal::Repeated { edit: place });
        }
        if self.logged.contains(movement) {
            return Err(PlanEditRefusal::Logged(movement.clone()));
        }
        Ok(())
    }

    fn apply(&mut self, edit: &PlanEdit) {
        match edit {
            PlanEdit::Retarget { line, set, target } => self.rewrite_sets(*line, |sets| {
                if let Some(held) = sets.get_mut(*set) {
                    *held = *target;
                }
            }),
            PlanEdit::AddSet { line } => self.rewrite_sets(*line, |sets| {
                sets.push(sets.last().copied().unwrap_or_default());
            }),
            PlanEdit::RemoveSet { line, set } => self.rewrite_sets(*line, |sets| {
                sets.remove(*set);
            }),
            PlanEdit::Swap { line, movement } => {
                let unit = |movement: &MovementId| {
                    self.find(movement).map(|movement| movement.loading().unit())
                };
                let is_read_alike = self
                    .lines
                    .get(*line)
                    .is_some_and(|held| unit(held.movement()) == unit(movement));

                self.rewrite(*line, |held| {
                    let targets = held.targets().clone();
                    let targets = match is_read_alike {
                        true => targets,
                        false => targets.without_loads(),
                    };
                    PlanEntry::new(movement.clone(), targets)
                });
            }
            PlanEdit::AddMovement(movement) => {
                self.lines.push(PlanEntry::new(movement.clone(), Targets::default()));
            }
            PlanEdit::RemoveMovement { line } => {
                self.lines.remove(*line);
            }
            PlanEdit::SetRest { line, rest } => self.rewrite(*line, |held| {
                let targets = held.targets().clone().with_rest(*rest);
                PlanEntry::new(held.movement().clone(), targets)
            }),
        }
    }

    // The loads of a line that was written are kept to the cent, and a line left with no set is open.
    fn rewrite(&mut self, line: usize, rewritten: impl FnOnce(&PlanEntry) -> PlanEntry) {
        if let Some(held) = self.lines.get_mut(line) {
            let entry = rewritten(held);
            *held = PlanEntry::new(entry.movement().clone(), entry.targets().clone().in_cents());
        }
    }

    fn rewrite_sets(&mut self, line: usize, change: impl FnOnce(&mut Vec<SetTarget>)) {
        self.rewrite(line, |held| {
            let mut sets = held.targets().sets().unwrap_or_default().to_vec();
            change(&mut sets);

            let targets = held.targets().clone();
            let targets = targets.with_sets((!sets.is_empty()).then_some(sets));
            PlanEntry::new(held.movement().clone(), targets)
        });
    }

    fn refuse_bounds(&self) -> Result<(), PlanEditRefusal> {
        let entered = self.lines.iter().enumerate();
        let entered = entered.filter(|(_, line)| !line.is_held_in(self.held.entries()));

        for (line, entry) in entered {
            let sets = entry.targets().sets().unwrap_or_default();
            if sets.len() > *Targets::SCHEME.end() {
                return Err(PlanEditRefusal::SetCount { line });
            }

            let is_past_bound =
                |target: &SetTarget| target.load().is_some_and(HeldLoad::is_past_bound);
            if let Some(set) = sets.iter().position(is_past_bound) {
                return Err(PlanEditRefusal::LoadBound { line, set });
            }
        }

        match WorkoutProposal::LINES.contains(&self.lines.len()) {
            true => Ok(()),
            false => Err(PlanEditRefusal::LineCount),
        }
    }

    fn find(&self, id: &MovementId) -> Option<&Movement> {
        self.movements.iter().find(|movement| movement.id() == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::movement::{Aliases, Equipment, Movement, OwnMovement, Pattern};
    use crate::values::{Name, TargetReps};

    fn id(movement: &str) -> MovementId {
        MovementId::new(movement).unwrap()
    }

    fn target(reps: i64, kg: f64) -> SetTarget {
        SetTarget::new(
            Some(TargetReps::new(reps).unwrap()),
            Some(HeldLoad::new(kg).unwrap()),
        )
    }

    fn line(movement: &str, sets: &[SetTarget]) -> PlanEntry {
        PlanEntry::new(id(movement), Targets::new(Some(sets.to_vec()), None))
    }

    fn movement(name: &str, equipment: Equipment) -> Movement {
        let own = OwnMovement::new(
            id(name),
            Name::new(name),
            Pattern::Press,
            equipment,
            equipment.step(),
            Aliases::default(),
        );
        Movement::own(&own, None)
    }

    #[test]
    fn a_line_comes_to_ask_the_sets_and_the_rest_it_is_given() {
        let movements = [movement("big-press", Equipment::Barbell)];
        let rest = |seconds: i64| Some(RestSeconds::new(seconds).unwrap());
        let held = Targets::new(Some(vec![target(5, 80.0); 3]), rest(90));
        let plan = Plan::new(
            "Big day".to_owned(),
            vec![PlanEntry::new(id("big-press"), held.clone())],
        );

        let longer = vec![
            target(5, 80.0),
            target(3, 90.0),
            target(1, 100.0),
            target(1, 100.0),
        ];
        let asked = [
            held.clone(),
            Targets::new(Some(longer), rest(120)),
            Targets::new(Some(vec![target(5, 80.0)]), None),
            Targets::new(None, rest(90)),
        ];
        for asked in asked {
            let edits = PlanEdit::retargeted(0, &held, &asked);
            assert_eq!(edits.is_empty(), asked == held);

            let revised = PlanRevision::new(&plan, &BTreeSet::new(), &movements).run(&edits);
            let line = PlanEntry::new(id("big-press"), asked);
            assert_eq!(revised, Ok(plan.with_entries(vec![line])));
        }
    }

    #[test]
    fn only_a_line_that_was_written_is_judged_and_kept_to_the_cent() {
        let movements = [
            movement("big-press", Equipment::Barbell),
            movement("small-press", Equipment::Machine),
        ];
        let frozen = line("big-press", &[target(5, 1e300)]);
        let plan = Plan::new(
            "Big day".to_owned(),
            vec![frozen.clone(), line("small-press", &[target(5, 20.0)])],
        );
        let logged = BTreeSet::new();
        let revised = |edits: &[PlanEdit]| PlanRevision::new(&plan, &logged, &movements).run(edits);
        let retarget = |line: usize, kg: f64| PlanEdit::Retarget {
            line,
            set: 0,
            target: target(5, kg),
        };

        let rounded = line("small-press", &[target(5, 20.13)]);
        assert_eq!(
            revised(&[retarget(1, 20.125)]),
            Ok(plan.with_entries(vec![frozen, rounded]))
        );

        let past_bound = PlanEditRefusal::LoadBound { line: 0, set: 0 };
        assert_eq!(revised(&[retarget(0, 2000.01)]), Err(past_bound));
    }
}

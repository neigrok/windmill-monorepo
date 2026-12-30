use std::collections::BTreeMap;

use crate::errors::RoadmapError;
use crate::ids::StepId;
use crate::intent::RecordWrites;
use crate::records::Step;

// A roadmap's steps in authored order, and where in it each stands.
#[derive(Clone, Default)]
pub struct Steps {
    in_order: Vec<Step>,
    positions: BTreeMap<StepId, usize>,
}

impl Steps {
    pub fn new(mut in_order: Vec<Step>) -> Result<Steps, RoadmapError> {
        in_order.sort_by(|first, second| first.authored_order().cmp(&second.authored_order()));

        let mut positions = BTreeMap::new();
        for (position, step) in in_order.iter().enumerate() {
            if positions.insert(step.id().clone(), position).is_some() {
                return Err(RoadmapError::DuplicateStep(step.id().clone()));
            }
        }

        Ok(Steps {
            in_order,
            positions,
        })
    }

    // Each step that is written takes its place among the others, which are in order already: one pass, however many come.
    pub fn with_writes(self, written: &RecordWrites<Step>) -> Steps {
        if written.is_empty() {
            return self;
        }

        let writes = written.writes().into_iter();
        let mut landed: Vec<Step> =
            writes.map(|write| write.onto(self.step(write.record().id()))).collect();
        landed.sort_by(|first, second| first.authored_order().cmp(&second.authored_order()));

        let mut in_order = Vec::with_capacity(self.in_order.len() + landed.len());
        let mut moved_to = Vec::with_capacity(self.in_order.len());
        let mut landed = landed.into_iter().peekable();
        for held in self.in_order {
            while let Some(step) =
                landed.next_if(|step| step.authored_order() < held.authored_order())
            {
                in_order.push(step);
            }

            moved_to.push(in_order.len());
            if written.get(held.id()).is_none() {
                in_order.push(held);
            }
        }
        in_order.extend(landed);

        let mut positions = self.positions;
        for position in positions.values_mut() {
            *position = moved_to[*position];
        }
        for (position, step) in in_order.iter().enumerate() {
            if written.get(step.id()).is_some() {
                positions.insert(step.id().clone(), position);
            }
        }

        Steps {
            in_order,
            positions,
        }
    }

    // Whether a step is present has no part in the order, so each stays where it stands.
    pub fn with_lives(self, lives: &BTreeMap<&StepId, bool>) -> Steps {
        let steps = self.in_order.into_iter();
        let in_order = steps.map(|step| match lives.get(step.id()) {
            Some(&present) => step.with_present(present),
            None => step,
        });

        Steps {
            in_order: in_order.collect(),
            ..self
        }
    }

    pub fn steps(&self) -> &[Step] {
        &self.in_order
    }

    pub fn step(&self, id: &StepId) -> Option<&Step> {
        let position = self.positions.get(id)?;

        self.in_order.get(*position)
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use proptest::test_runner::TestRunner;

    use crate::ids::FracKey;
    use crate::intent::{StepRegister, Write};
    use crate::time::RecordStamp;

    use super::*;

    #[test]
    fn steps_written_stand_where_they_would_had_they_been_read_so() {
        let step = |(task, place): (usize, usize)| {
            Step::new(
                StepId::new(&format!("Task {task}")).unwrap(),
                RecordStamp::Unstamped,
            )
            .with_ord(FracKey::new(&format!("a{place}")))
        };
        let placed = || prop::collection::btree_map(0..12usize, 0..4usize, 0..10);
        let mut runner = TestRunner::deterministic();

        let outcome = runner.run(&(placed(), placed()), |(held, written)| {
            let mut writes = RecordWrites::default();
            for (&task, &place) in &written {
                let relabelled = step((task, place)).with_label("Bigger task".to_owned());
                writes.add(Write::new(
                    relabelled,
                    &[StepRegister::Label, StepRegister::Ord],
                ));
            }
            let steps = Steps::new(held.clone().into_iter().map(step).collect()).unwrap();
            let after = steps.with_writes(&writes);

            let untouched = held.into_iter().filter(|(task, _)| !written.contains_key(task));
            let relabelled = written
                .iter()
                .map(|(&task, &place)| step((task, place)).with_label("Bigger task".to_owned()));
            let read_so = Steps::new(untouched.map(step).chain(relabelled).collect()).unwrap();

            prop_assert_eq!(after.steps(), read_so.steps());
            for step in read_so.steps() {
                prop_assert_eq!(after.step(step.id()), Some(step));
            }
            Ok(())
        });

        outcome.unwrap();
    }

    #[test]
    fn a_step_that_comes_back_is_found_where_it_stood() {
        let step = |id: &str| Step::new(StepId::new(id).unwrap(), RecordStamp::Unstamped);
        let steps = Steps::new(vec![
            step("small task").with_present(false),
            step("big task"),
        ])
        .unwrap();
        let small_task = StepId::new("small task").unwrap();

        let after = steps.with_lives(&BTreeMap::from([(&small_task, true)]));

        assert_eq!(after.steps(), [step("big task"), step("small task")]);
        assert_eq!(after.step(&small_task), Some(&step("small task")));
    }
}

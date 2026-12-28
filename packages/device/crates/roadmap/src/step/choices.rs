use std::collections::BTreeSet;
use std::sync::Arc;

use product_roadmap::ids::StepId;

use crate::board::BoardRow;

// Which of a step's two lists of others a person changes: those it follows, or those that follow it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Requires,
    Opens,
}

// The steps that can be linked to one, as words narrow them. Those linked already lead, then the ones that can be done now, that wait, and that are done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepChoices {
    rows: Vec<Arc<BoardRow>>,
    linked: BTreeSet<StepId>,
    // Those that would close a loop, in authored order: told of, and never chosen.
    looping: Vec<Arc<BoardRow>>,
}

impl StepChoices {
    pub fn new(
        rows: Vec<Arc<BoardRow>>,
        linked: BTreeSet<StepId>,
        looping: Vec<Arc<BoardRow>>,
    ) -> StepChoices {
        let mut rows = rows;
        rows.sort_by_key(|row| row.reach());

        StepChoices {
            rows,
            linked,
            looping,
        }
    }

    // The ones that lead, which stay where they were when the list was opened, whatever is ticked since.
    pub fn with_leading(self, leading: &[StepId]) -> StepChoices {
        let mut rows = self.rows;
        rows.sort_by_key(|row| !leading.contains(row.step()));

        StepChoices { rows, ..self }
    }

    pub fn rows(&self) -> &[Arc<BoardRow>] {
        &self.rows
    }

    pub fn is_linked(&self, step: &StepId) -> bool {
        self.linked.contains(step)
    }

    pub fn looping(&self) -> &[Arc<BoardRow>] {
        &self.looping
    }
}

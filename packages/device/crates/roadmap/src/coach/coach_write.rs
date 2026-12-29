use product_roadmap::ids::{StepId, TreeId};
use product_roadmap::records::EdgeKey;
use product_roadmap::values::SubtaskLabel;

use crate::acts::mark_step::StepMark;
use crate::words::StepWords;

// What a call of Coach's writes, checked against the roadmap as it stands: one of the things a person does to a step by hand.
#[derive(Clone)]
pub enum StepWrite {
    Mark(StepId, StepMark),
    // New words, new subtasks, or both of them.
    Change {
        step: StepId,
        words: StepWords,
        subtasks: Vec<SubtaskLabel>,
    },
    Create {
        words: StepWords,
        prerequisites: Vec<StepId>,
    },
    Link(EdgeKey),
}

#[derive(Clone)]
pub struct CoachWrite {
    tree: TreeId,
    write: StepWrite,
}

impl CoachWrite {
    pub fn new(tree: TreeId, write: StepWrite) -> CoachWrite {
        CoachWrite { tree, write }
    }

    pub fn tree(&self) -> TreeId {
        self.tree
    }

    pub fn write(&self) -> &StepWrite {
        &self.write
    }
}

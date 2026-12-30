use product_roadmap::ids::TreeId;
use product_roadmap::reads::graph::StepState;

use crate::acts::mark_step::StepMark;
use crate::coach::coach_write::{CoachWrite, StepWrite};
use crate::coach::input::CallInput;
use crate::coach::refusal::{CoachRefusal, RefusalCode};
use crate::coach::standing::StandingRoadmaps;

// Marks a step done, or not done, as the step's own page does.
pub struct SetProgress<'c> {
    tree: &'c str,
    step: &'c str,
    is_done: bool,
}

impl<'c> SetProgress<'c> {
    pub fn new(input: CallInput<'c>) -> Result<SetProgress<'c>, CoachRefusal> {
        Ok(SetProgress {
            tree: input.text("treeId")?,
            step: input.text("nodeId")?,
            is_done: input.text("status")? == "complete",
        })
    }

    pub fn answer(
        &self,
        roadmaps: &StandingRoadmaps,
        about: Option<TreeId>,
    ) -> Result<CoachWrite, CoachRefusal> {
        let roadmap = roadmaps.writable(self.tree, about, &[self.step])?;
        let step = roadmap.step(self.step)?.id();
        let refused = |code| Err(CoachRefusal::naming(code, self.step));

        if !roadmap.roadmap().takes_mark(step) {
            return refused(RefusalCode::OpensRoadmap);
        }
        let state = roadmap.graph().state(step);
        if self.is_done && state == Some(StepState::Locked) {
            return refused(RefusalCode::StepLocked);
        }
        if self.is_done == (state == Some(StepState::Complete)) {
            return refused(RefusalCode::NoChange);
        }

        let mark = match self.is_done {
            true => StepMark::Complete {
                out_of_order: false,
            },
            false => StepMark::Reset,
        };
        let write = StepWrite::Mark(step.clone(), mark);
        Ok(CoachWrite::new(roadmap.tree(), write))
    }
}

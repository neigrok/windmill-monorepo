use product_roadmap::ids::TreeId;
use product_roadmap::records::EdgeKey;

use crate::coach::coach_write::{CoachWrite, StepWrite};
use crate::coach::input::CallInput;
use crate::coach::refusal::{CoachRefusal, RefusalCode};
use crate::coach::standing::StandingRoadmaps;

// Lets a step wait on one more. One it follows already closes no loop, for nothing changes.
pub struct Connect<'c> {
    tree: &'c str,
    step: &'c str,
    prerequisite: &'c str,
}

impl<'c> Connect<'c> {
    pub fn new(input: CallInput<'c>) -> Result<Connect<'c>, CoachRefusal> {
        Ok(Connect {
            tree: input.text("treeId")?,
            step: input.text("nodeId")?,
            prerequisite: input.text("prerequisiteId")?,
        })
    }

    pub fn answer(
        &self,
        roadmaps: &StandingRoadmaps,
        about: Option<TreeId>,
    ) -> Result<CoachWrite, CoachRefusal> {
        let roadmap = roadmaps.writable(self.tree, about, &[self.step, self.prerequisite])?;
        if roadmap.is_full_for(0, 1, 0) {
            return Err(CoachRefusal::naming(RefusalCode::OverLimit, self.tree));
        }
        let step = roadmap.step(self.step)?.id();
        let prerequisite = roadmap.step(self.prerequisite)?.id();

        let followed = roadmap.graph().followed(step);
        if followed.iter().any(|followed| followed.step().id() == prerequisite) {
            return Err(CoachRefusal::naming(RefusalCode::NoChange, self.step));
        }
        let after = roadmap.graph().after(step);
        if after.iter().any(|after| after.id() == prerequisite) {
            return Err(CoachRefusal::naming(RefusalCode::ClosesCycle, self.step));
        }

        let link = EdgeKey::new(prerequisite.clone(), step.clone());
        Ok(CoachWrite::new(roadmap.tree(), StepWrite::Link(link)))
    }
}

use product_roadmap::ids::{StepId, TreeId};
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, RoadmapAct};
use crate::errors::{ActError, Refusal};
use crate::held_step::HeldStep;
use crate::reading::RoadmapReading;
use crate::words::StepWords;

// New words for a step, of which only those that differ are written.
pub struct ChangeStep {
    tree: TreeId,
    step: StepId,
    words: StepWords,
}

impl ChangeStep {
    pub fn new(tree: TreeId, step: StepId, words: StepWords) -> ChangeStep {
        ChangeStep { tree, step, words }
    }

    pub fn decision(&self, held: HeldStep) -> Result<Decision<()>, Refusal> {
        held.refuse_unknown()?;

        let changes = self.words.changes(held.step());
        if changes.is_empty() {
            return Ok(Decision::new((), None));
        }

        let changed = changes.into_iter().fold(held.revival(), |changed, (field, value)| {
            changed.with_value(field, value)
        });
        Ok(Decision::new((), Some(held.draft(changed))))
    }
}

impl RoadmapAct for ChangeStep {
    type Made = ();

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<()>, ActError> {
        let held = RoadmapReading::new(desk.store())?.step(self.tree, &self.step)?;

        Ok(self.decision(held)?)
    }
}

use device_kit::draft::Draft;
use product_roadmap::ids::{StepId, TreeId};
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, RoadmapAct};
use crate::drawn::RoadmapScope;
use crate::errors::{ActError, Refusal};
use crate::held_step::HeldStep;
use crate::reading::RoadmapReading;
use crate::words::StepWords;

// New words for a step, of which only those that differ are written.
#[derive(Clone)]
pub struct ChangeStep {
    tree: TreeId,
    step: StepId,
    words: StepWords,
}

impl ChangeStep {
    pub fn new(tree: TreeId, step: StepId, words: StepWords) -> ChangeStep {
        ChangeStep { tree, step, words }
    }

    // Brings a deleted step back with these words, or as it was where they change nothing.
    pub fn revived(&self, held: HeldStep) -> (RoadmapScope, Draft) {
        let changes = self.words.changes(held.step()).into_iter();
        let changed = changes.fold(held.revival(), |changed, (field, value)| {
            changed.with_value(field, value)
        });

        held.draft(changed)
    }

    pub fn decision(&self, held: HeldStep) -> Result<Decision<()>, Refusal> {
        held.refuse_unknown()?;

        if self.words.changes(held.step()).is_empty() {
            return Ok(Decision::new((), None));
        }

        Ok(Decision::new((), Some(self.revived(held))))
    }
}

impl RoadmapAct for ChangeStep {
    type Made = ();

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<()>, ActError> {
        let held = RoadmapReading::new(desk.store())?.step(self.tree, &self.step)?;

        Ok(self.decision(held)?)
    }
}

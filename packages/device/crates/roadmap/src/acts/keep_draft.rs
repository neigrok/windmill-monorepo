use device_kit::draft::Draft;
use product_roadmap::ids::{StepId, TreeId};
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, RoadmapAct};
use crate::drawn::RoadmapScope;
use crate::errors::ActError;
use crate::reading::RoadmapReading;
use crate::step::draft::{StepDraft, StepDrafts};

// Keeps what is typed on a step's page until it is saved, on this phone alone. Words that are all gone leave nothing kept, and so does a step that its person has deleted here, or made by now from the form that was typed in.
#[derive(Clone)]
pub struct KeepDraft {
    tree: TreeId,
    step: StepId,
    draft: StepDraft,
}

impl KeepDraft {
    pub fn new(tree: TreeId, step: StepId, draft: StepDraft) -> KeepDraft {
        KeepDraft { tree, step, draft }
    }

    pub fn decision(&self, drafts: StepDrafts) -> Decision<()> {
        let kept = drafts.clone().with_draft(self.step.clone(), self.draft.clone());
        if kept == drafts {
            return Decision::new((), None);
        }

        let row = Draft::new().with_device_row(&StepDrafts::key(self.tree), kept.row());
        Decision::new((), Some((RoadmapScope::Account, row)))
    }
}

impl RoadmapAct for KeepDraft {
    type Made = ();

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<()>, ActError> {
        let mut reading = RoadmapReading::new(desk.store())?;
        let is_made = self.draft.new_step().is_some()
            && reading.step(self.tree, &self.step)?.step().is_some();
        if is_made || reading.has_deleted(self.tree, &self.step)? {
            return Ok(Decision::new((), None));
        }

        let drafts = reading.drafts(self.tree)?;
        Ok(self.decision(drafts))
    }
}

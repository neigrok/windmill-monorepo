use device_kit::draft::Draft;
use product_roadmap::ids::{StepId, TreeId};
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, RoadmapAct};
use crate::drawn::RoadmapScope;
use crate::errors::ActError;
use crate::reading::RoadmapReading;
use crate::step::draft::{StepDraft, StepDrafts};

// Keeps what is typed on a step's page until it is saved, on this phone alone. Words that are all gone leave nothing kept.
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
        let drafts = RoadmapReading::new(desk.store())?.drafts(self.tree)?;

        Ok(self.decision(drafts))
    }
}

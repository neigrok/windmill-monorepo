use product_roadmap::ids::{StepId, TreeId};
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, IdMint, RoadmapAct};
use crate::drawn::{DrawnRecord, RoadmapScope};
use crate::errors::ActError;

// An id for a roadmap that a person begins to make, so that made twice it is made once. Nothing is written yet.
#[derive(Clone)]
pub struct MintRoadmapId;

impl RoadmapAct for MintRoadmapId {
    type Made = TreeId;

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<TreeId>, ActError> {
        let mint = IdMint::new(RoadmapScope::Account, DrawnRecord::TREE);
        let tree = mint.id(desk, |id| TreeId::new(id).ok())?;

        Ok(Decision::new(tree, None))
    }
}

// The same for a step of one roadmap.
#[derive(Clone)]
pub struct MintStepId {
    tree: TreeId,
}

impl MintStepId {
    pub fn new(tree: TreeId) -> MintStepId {
        MintStepId { tree }
    }
}

impl RoadmapAct for MintStepId {
    type Made = StepId;

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<StepId>, ActError> {
        let mint = IdMint::new(RoadmapScope::Tree(self.tree), DrawnRecord::STEP);
        let step = mint.id(desk, |id| StepId::new(id).ok())?;

        Ok(Decision::new(step, None))
    }
}

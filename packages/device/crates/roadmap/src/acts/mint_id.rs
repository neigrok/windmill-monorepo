use product_roadmap::ids::TreeId;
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

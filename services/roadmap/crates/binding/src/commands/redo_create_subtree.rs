use std::sync::Arc;

use sync_core::id::RecordId;
use sync_core::json::Json;
use sync_core::versions::Slot;
use sync_server::errors::RuleError;
use sync_server::ports::inverse::{InverseCall, Undo};
use sync_server::ports::product::{Declared, Locked};
use sync_server::refusal::{Refusal, RefusalCode};

use crate::codec::{RecordCodec, RoadmapType};
use crate::commands::create_subtree::{CreateSubtree, Planting};
use crate::discovery::{Discovery, OwnerReads};
use crate::errors::WireRefusals;

// `roadmap.redoCreateSubtree` (R-8): while the step's `branch` is still the one the Undo wrote, a new subtree under a
// fresh id, planted as `roadmap.createSubtree` plants one.
pub struct RedoCreateSubtree<O> {
    codec: Arc<RecordCodec>,
    planter: CreateSubtree<O>,
}

impl<O> RedoCreateSubtree<O> {
    pub fn new(
        codec: Arc<RecordCodec>,
        discovery: Arc<Discovery<O>>,
        refusals: Arc<WireRefusals>,
    ) -> Self {
        Self {
            planter: CreateSubtree::new(Arc::clone(&codec), discovery, refusals),
            codec,
        }
    }

    pub fn planting(&self, args: &Json) -> Result<Planting, Refusal> {
        let input = args.get("input").ok_or_else(|| Refusal::new(RefusalCode::Invalid))?;
        Planting::new(input)
    }

    pub async fn declare<T, L: Locked<T>>(
        &self,
        call: &InverseCall<'_>,
        locked: &mut L,
    ) -> Result<Declared, RuleError>
    where
        O: OwnerReads<T>,
    {
        let planting = self.planting(call.args())?;
        self.planter.reached(&planting, call.intent().caller(), false, locked).await
    }

    pub fn proves(&self, call: &InverseCall<'_>) -> bool {
        let Ok(planting) = self.planting(call.args()) else {
            return false;
        };

        let step = RecordId::named(planting.step().as_str());
        let branch = self.codec.address(
            &self.codec.tree_scope(planting.tree()),
            RoadmapType::Node,
            &step,
        );
        call.evidence().owns(&branch, &Slot::Field(Box::from("branch")))
    }

    pub async fn undo<T, L: Locked<T>>(
        &self,
        call: &InverseCall<'_>,
        locked: &mut L,
    ) -> Result<Undo, RuleError> {
        let planting = self.planting(call.args())?;

        let planted = self.planter.plant(&planting, call.intent().caller(), None, locked).await?;
        Ok(Undo::Applied {
            effects: planted.effects().clone(),
            write: planted.write().to_vec(),
        })
    }
}

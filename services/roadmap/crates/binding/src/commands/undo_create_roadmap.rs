use std::slice;
use std::sync::Arc;

use domain::ids::TreeId;
use sync_core::id::RecordId;
use sync_core::json::Json;
use sync_core::record::LifeState;
use sync_core::seq::Seq;
use sync_server::errors::RuleError;
use sync_server::ports::inverse::{InverseCall, SkipCode, Undo};
use sync_server::ports::product::{CommandDelta, Declared, Effects, Locked, WriteStamp};
use sync_server::ports::store::Stored;
use sync_server::refusal::{Refusal, RefusalCode};

use crate::codec::{RecordCodec, RoadmapType};
use crate::discovery::{Discovery, OwnerReads};
use crate::errors::WireRefusals;

// `roadmap.undoCreateRoadmap` (K-3): while nothing reads the roadmap but its own act, it dies as any root dies. An
// Undo deletes no step elsewhere.
pub struct UndoCreateRoadmap<O> {
    codec: Arc<RecordCodec>,
    discovery: Arc<Discovery<O>>,
    refusals: Arc<WireRefusals>,
}

impl<O> UndoCreateRoadmap<O> {
    pub fn new(
        codec: Arc<RecordCodec>,
        discovery: Arc<Discovery<O>>,
        refusals: Arc<WireRefusals>,
    ) -> Self {
        Self {
            codec,
            discovery,
            refusals,
        }
    }

    pub fn created(&self, args: &Json) -> Result<TreeId, Refusal> {
        let tree = args.get("input").and_then(|input| input.get("tree")?.as_str());
        let tree = tree.and_then(|tree| TreeId::new(tree).ok());
        tree.ok_or_else(|| Refusal::new(RefusalCode::Invalid))
    }

    pub async fn declare<T, L: Locked<T>>(
        &self,
        call: &InverseCall<'_>,
        locked: &mut L,
    ) -> Result<Declared, RuleError>
    where
        O: OwnerReads<T>,
    {
        let tree = self.created(call.args())?;
        let owner = call.intent().caller();
        let trees = self.discovery.find_trees(locked.storage(), owner).await?;

        let openers =
            self.discovery.find_openers(locked.storage(), owner, &trees, &[tree], None).await?;
        Ok(Declared::new(
            self.discovery.opener_scopes(owner, &trees, &openers),
        ))
    }

    pub fn proves(&self, call: &InverseCall<'_>) -> bool {
        let Ok(tree) = self.created(call.args()) else {
            return false;
        };

        let account = self.codec.account_scope(call.intent().caller());
        let record =
            self.codec.address(&account, RoadmapType::Tree, &RecordId::named(&tree.text()));
        let evidence = call.evidence();
        evidence.covers_record(&record) && evidence.covers_scope(&self.codec.tree_scope(tree))
    }

    pub async fn undo<T, L: Locked<T>>(
        &self,
        call: &InverseCall<'_>,
        locked: &mut L,
    ) -> Result<Undo, RuleError>
    where
        O: OwnerReads<T>,
    {
        let tree = self.created(call.args())?;
        let owner = call.intent().caller();

        let own = locked.own_scope();
        let tree_id = RecordId::named(&tree.text());
        let tree_type = self.codec.type_decl(RoadmapType::Tree).id();
        let stored = locked.find_stored(&own, tree_type, slice::from_ref(&tree_id)).await?;
        let Some(Stored::Row(record)) = stored.into_iter().next() else {
            return Err(Refusal::new(RefusalCode::Invalid).into());
        };
        let address = self.codec.address(own.key(), RoadmapType::Tree, &tree_id);
        if self.codec.tree(&address, record.record().lattices())?.parent().is_some() {
            return Err(self.refusals.not_a_root().into());
        }

        let overlay = locked.declared(&self.codec.overlay_scope(owner, tree))?;
        let written = locked.head(&overlay).map_or(Seq::ZERO, |head| head.seq());
        if written > Seq::ZERO {
            return Ok(Undo::Skipped(SkipCode::ScopeChanged));
        }

        let trees = self.discovery.find_trees(locked.storage(), owner).await?;
        let openers =
            self.discovery.find_openers(locked.storage(), owner, &trees, &[tree], None).await?;
        if !openers.is_empty() {
            return Ok(Undo::Skipped(SkipCode::ScopeChanged));
        }

        let mut effects = Effects::new();
        let ended = self
            .codec
            .existing(RoadmapType::Tree, &record)
            .with_life(LifeState::Dead, WriteStamp::Minted);
        effects.push(own.key().clone(), CommandDelta::new(ended));
        Ok(Undo::Applied {
            effects,
            write: Vec::new(),
        })
    }
}

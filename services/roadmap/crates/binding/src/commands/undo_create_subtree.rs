use std::collections::BTreeSet;
use std::slice;
use std::sync::Arc;

use domain::branches::Branches;
use domain::ids::{StepId, TreeId};
use domain::records::{Life, Parent};
use sync_core::id::{RecordId, ScopeKey};
use sync_core::json::Json;
use sync_core::record::LifeState;
use sync_core::seq::Seq;
use sync_core::versions::Slot;
use sync_server::errors::RuleError;
use sync_server::ports::inverse::{InverseCall, SkipCode, Undo};
use sync_server::ports::product::{CommandDelta, Declared, Effects, Locked, WriteStamp};
use sync_server::ports::store::Stored;
use sync_server::refusal::{Refusal, RefusalCode};

use crate::codec::{RecordCodec, RoadmapType};
use crate::discovery::{Discovery, OwnerReads};

// What an Undo of creating a subtree names: the holder `tree`, its `step`, and the `subtree` the act planted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlantedSubtree {
    tree: TreeId,
    step: StepId,
    subtree: TreeId,
}

impl PlantedSubtree {
    pub fn new(args: &Json) -> Result<Self, Refusal> {
        let input = args.get("input");
        let tree = |name: &str| input?.get(name)?.as_str().and_then(|id| TreeId::new(id).ok());
        let step =
            input.and_then(|input| input.get("step")?.as_str()).and_then(|id| StepId::new(id).ok());
        let (Some(tree), Some(step), Some(subtree)) = (tree("tree"), step, tree("subtree")) else {
            return Err(Refusal::new(RefusalCode::Invalid));
        };

        Ok(Self {
            tree,
            step,
            subtree,
        })
    }

    pub fn tree(&self) -> TreeId {
        self.tree
    }

    pub fn step(&self) -> &StepId {
        &self.step
    }

    pub fn subtree(&self) -> TreeId {
        self.subtree
    }

    pub fn place(&self) -> Parent {
        Parent::new(self.tree, self.step.clone())
    }
}

// `roadmap.undoCreateSubtree` (R-8): while nothing reads the subtree but its own act, it dies and the step's `branch`
// clears, together.
pub struct UndoCreateSubtree<O> {
    codec: Arc<RecordCodec>,
    discovery: Arc<Discovery<O>>,
}

impl<O> UndoCreateSubtree<O> {
    pub fn new(codec: Arc<RecordCodec>, discovery: Arc<Discovery<O>>) -> Self {
        Self { codec, discovery }
    }

    pub async fn declare<T, L: Locked<T>>(
        &self,
        call: &InverseCall<'_>,
        locked: &mut L,
    ) -> Result<Declared, RuleError>
    where
        O: OwnerReads<T>,
    {
        let planted = PlantedSubtree::new(call.args())?;
        let owner = call.intent().caller();
        let trees = self.discovery.find_trees(locked.storage(), owner).await?;
        let branches = Branches::new(trees.iter().collect());

        let alive = [planted.tree(), planted.subtree()]
            .into_iter()
            .filter(|&tree| branches.tree(tree).is_some_and(Life::present));
        let mut scopes: BTreeSet<ScopeKey> =
            alive.map(|tree| self.codec.tree_scope(tree)).collect();

        let place = planted.place();
        let dying = [planted.subtree()];
        let openers = self
            .discovery
            .find_openers(locked.storage(), owner, &trees, &dying, Some(&place))
            .await?;
        scopes.extend(self.discovery.opener_scopes(owner, &trees, &openers));
        Ok(Declared::new(scopes))
    }

    pub fn proves(&self, call: &InverseCall<'_>) -> bool {
        let Ok(planted) = PlantedSubtree::new(call.args()) else {
            return false;
        };

        let evidence = call.evidence();
        let account = self.codec.account_scope(call.intent().caller());
        let step = RecordId::named(planted.step().as_str());
        let branch = self.codec.address(
            &self.codec.tree_scope(planted.tree()),
            RoadmapType::Node,
            &step,
        );
        let subtree = RecordId::named(&planted.subtree().text());
        let record = self.codec.address(&account, RoadmapType::Tree, &subtree);

        evidence.owns(&branch, &Slot::Field(Box::from("branch")))
            && evidence.covers_record(&record)
            && evidence.covers_scope(&self.codec.tree_scope(planted.subtree()))
    }

    pub async fn undo<T, L: Locked<T>>(
        &self,
        call: &InverseCall<'_>,
        locked: &mut L,
    ) -> Result<Undo, RuleError>
    where
        O: OwnerReads<T>,
    {
        let planted = PlantedSubtree::new(call.args())?;
        let owner = call.intent().caller();

        let own = locked.own_scope();
        let subtree_id = RecordId::named(&planted.subtree().text());
        let tree_type = self.codec.type_decl(RoadmapType::Tree).id();
        let stored = locked.find_stored(&own, tree_type, slice::from_ref(&subtree_id)).await?;
        let Some(Stored::Row(record)) = stored.into_iter().next() else {
            return Err(Refusal::new(RefusalCode::Invalid).into());
        };
        let address = self.codec.address(own.key(), RoadmapType::Tree, &subtree_id);
        let subtree = self.codec.tree(&address, record.record().lattices())?;
        if subtree.parent() != Some(&planted.place()) {
            return Err(Refusal::new(RefusalCode::Invalid).into());
        }

        let overlay = locked.declared(&self.codec.overlay_scope(owner, planted.subtree()))?;
        let written = locked.head(&overlay).map_or(Seq::ZERO, |head| head.seq());
        if written > Seq::ZERO {
            return Ok(Undo::Skipped(SkipCode::ScopeChanged));
        }

        let trees = self.discovery.find_trees(locked.storage(), owner).await?;
        let place = planted.place();
        let dying = [planted.subtree()];
        let openers = self
            .discovery
            .find_openers(locked.storage(), owner, &trees, &dying, Some(&place))
            .await?;
        if !openers.is_empty() {
            return Ok(Undo::Skipped(SkipCode::ScopeChanged));
        }

        let holder = locked.declared(&self.codec.tree_scope(planted.tree()))?;
        let step_id = RecordId::named(planted.step().as_str());
        let node_type = self.codec.type_decl(RoadmapType::Node).id();
        let stored = locked.find_stored(&holder, node_type, slice::from_ref(&step_id)).await?;
        let Some(Stored::Row(step)) = stored.into_iter().next() else {
            return Err(Refusal::new(RefusalCode::Invalid).into());
        };

        let mut effects = Effects::new();
        let ended = self
            .codec
            .existing(RoadmapType::Tree, &record)
            .with_life(LifeState::Dead, WriteStamp::Minted);
        effects.push(own.key().clone(), CommandDelta::new(ended));
        let cleared = self.codec.existing(RoadmapType::Node, &step);
        let cleared = self.codec.register(cleared, RoadmapType::Node, "branch", Json::Null);
        effects.push(holder.key().clone(), CommandDelta::new(cleared));
        Ok(Undo::Applied {
            effects,
            write: Vec::new(),
        })
    }
}

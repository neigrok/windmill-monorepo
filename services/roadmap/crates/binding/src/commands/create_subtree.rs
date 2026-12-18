use std::collections::BTreeSet;
use std::slice;
use std::sync::Arc;

use domain::branches::Branches;
use domain::commands::create_subtree::{Planting, ProposedId};
use domain::ids::{StepId, TreeId};
use domain::roadmap::Roadmap;
use sync_core::id::{RecordId, ScopeKey};
use sync_core::json::Json;
use sync_core::row::Row;
use sync_server::errors::RuleError;
use sync_server::ports::product::{
    CommandCall, CommandOutcome, Declared, Discovery, IdState, Locked, OwnScope, WriteEntry,
};
use sync_server::refusal::{Refusal, RefusalCode};

use crate::codec::{RecordCodec, RoadmapType};
use crate::errors::WireRefusals;
use crate::held::HeldRows;
use crate::reached::ReachedScopes;

// `roadmap.createSubtree`: plants a subtree under a step, or answers the subtree the step already owns.
pub struct CreateSubtree {
    codec: Arc<RecordCodec>,
    reached: Arc<ReachedScopes>,
    refusals: Arc<WireRefusals>,
}

impl CreateSubtree {
    pub fn new(
        codec: Arc<RecordCodec>,
        reached: Arc<ReachedScopes>,
        refusals: Arc<WireRefusals>,
    ) -> Self {
        Self {
            codec,
            reached,
            refusals,
        }
    }

    // `{tree, root, step, subtree}`, as `roadmap.createSubtree` takes them and `roadmap.redoCreateSubtree`'s input.
    pub fn planting(&self, args: &Json) -> Result<Planting, Refusal> {
        let tree = |name: &str| args.get(name)?.as_str().and_then(|id| TreeId::new(id).ok());
        let step = args.get("step").and_then(Json::as_str).and_then(|id| StepId::new(id).ok());
        let (Some(tree), Some(root), Some(step), Some(subtree)) =
            (tree("tree"), tree("root"), step, tree("subtree"))
        else {
            return Err(Refusal::new(RefusalCode::Invalid));
        };

        Ok(Planting::new(tree, root, step, subtree))
    }

    // The proposed subtree and the trees of the branch the step owns, those that stand.
    pub async fn find_reached<T, D: Discovery<T>>(
        &self,
        planting: &Planting,
        discovery: &mut D,
    ) -> Result<BTreeSet<ScopeKey>, RuleError> {
        let trees = self.reached.find_trees(discovery).await?;
        let branches = Branches::new(trees.iter().collect());
        let branch = branches.hanging_from(&planting.place());

        let mut scopes = BTreeSet::from([self.codec.tree_scope(planting.subtree())]);
        scopes.extend(self.reached.find_tree_targets(discovery, &branch).await?);
        Ok(scopes)
    }

    // The holder, its owner's overlay, the proposed subtree and the branch the step owns.
    pub async fn declare<T, D: Discovery<T>>(
        &self,
        call: &CommandCall<'_>,
        discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        let planting = self.planting(call.args())?;
        let owner = call.intent().caller();

        let mut scopes = self.find_reached(&planting, discovery).await?;
        scopes.insert(self.codec.tree_scope(planting.tree()));
        scopes.insert(self.codec.overlay_scope(owner, planting.tree()));
        Ok(Declared::new(scopes))
    }

    // Step 1 in the owner's trees, before the guards: the row of the subtree the step owns, if it owns one.
    pub async fn find_replay<T, O: OwnScope<T>>(
        &self,
        call: &CommandCall<'_>,
        own: &mut O,
    ) -> Result<Option<Row>, RuleError> {
        let planting = self.planting(call.args())?;
        let scope = own.own_scope();
        let tree_type = self.codec.type_decl(RoadmapType::Tree).id();
        let trees = own.find_rows(&scope, tree_type).await?;

        let rows = HeldRows::new().with_stored(scope.key(), trees.clone());
        let held = rows.stored(&self.codec)?;
        let Some(owned) = planting.owned(held.trees()) else {
            return Ok(None);
        };

        let owned = RecordId::named(&owned.text());
        let Some(owned) = trees.into_iter().find(|row| row.id() == &owned) else {
            unreachable!("the owned subtree is one of the trees the scope holds");
        };
        Ok(Some(owned))
    }

    // Step 1 under the locks: the subtree the step owns answers, the holder's step revived where it is dead.
    pub async fn replay<T, L: Locked<T>>(
        &self,
        call: &CommandCall<'_>,
        owned: Row,
        locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        let planting = self.planting(call.args())?;
        let rows = self.find_holder(&planting, HeldRows::new(), locked).await?;

        let held = rows.stored(&self.codec)?;
        let holder = held.roadmap(planting.tree());
        let step = holder.and_then(|holder| holder.step(planting.step()));
        let revived = planting.replay(step);

        let own = locked.own_scope();
        let called = RecordId::named(&planting.subtree().text());
        let write = WriteEntry::resolved(&owned, &called);
        let effects = self.codec.command_effects(&revived, own.key(), rows.stamps());
        Ok(CommandOutcome::new(effects, vec![write], None))
    }

    // Steps 2 to 6 under the locks: a subtree is planted.
    pub async fn run<T, L: Locked<T>>(
        &self,
        call: &CommandCall<'_>,
        locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        let planting = self.planting(call.args())?;
        let owner = call.intent().caller();

        let own = locked.own_scope();
        let tree_type = self.codec.type_decl(RoadmapType::Tree).id();
        let trees = locked.find_rows(&own, tree_type).await?;
        let rows = HeldRows::new().with_stored(own.key(), trees.clone());
        let rows = self.find_holder(&planting, rows, locked).await?;

        let step = RecordId::named(planting.step().as_str());
        let overlay = locked.declared(&self.codec.overlay_scope(owner, planting.tree()))?;
        let pointer_type = self.codec.type_decl(RoadmapType::Pointer).id();
        let pointers = locked.find_stored(&overlay, pointer_type, slice::from_ref(&step)).await?;
        let rows = rows.with_found(overlay.key(), pointers);
        let proposed = self.find_proposed(&planting, locked).await?;

        let held = rows.stored(&self.codec)?;
        let empty = Roadmap::empty(planting.tree());
        let changes = planting
            .create(held.roadmap(planting.tree()).unwrap_or(&empty), proposed)
            .map_err(|refusal| self.refusals.command_refusal(&refusal))?;

        let account = self.codec.account_scope(owner);
        let effects = self.codec.command_effects(&changes, &account, rows.stamps());
        let write = self.codec.planted_writes(&changes);
        Ok(CommandOutcome::new(effects, write, None))
    }

    // The holder's meta and the step, as the holder's lock holds them.
    pub async fn find_holder<T, L: Locked<T>>(
        &self,
        planting: &Planting,
        rows: HeldRows,
        locked: &mut L,
    ) -> Result<HeldRows, RuleError> {
        let holder = locked.declared(&self.codec.tree_scope(planting.tree()))?;
        let step = RecordId::named(planting.step().as_str());
        let node_type = self.codec.type_decl(RoadmapType::Node).id();
        let steps = locked.find_stored(&holder, node_type, slice::from_ref(&step)).await?;
        let meta = self.codec.meta_id();
        let meta_type = self.codec.type_decl(RoadmapType::Meta).id();
        let metas = locked.find_stored(&holder, meta_type, slice::from_ref(&meta)).await?;
        Ok(rows.with_found(holder.key(), steps).with_found(holder.key(), metas))
    }

    // Step 6: whether the proposed id names any record.
    pub async fn find_proposed<T, L: Locked<T>>(
        &self,
        planting: &Planting,
        locked: &mut L,
    ) -> Result<ProposedId, RuleError> {
        let own = locked.own_scope();
        let subtree = RecordId::named(&planting.subtree().text());
        let tree_decl = self.codec.type_decl(RoadmapType::Tree);
        let states = locked.find_id_states(&own, tree_decl, slice::from_ref(&subtree)).await?;
        if states.values().all(|state| matches!(state, IdState::None)) {
            return Ok(ProposedId::Free);
        }
        Ok(ProposedId::Taken)
    }
}

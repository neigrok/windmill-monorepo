use std::collections::BTreeSet;
use std::slice;
use std::sync::Arc;

use domain::branches::Branches;
use domain::commands::create_subtree::{Planting, ProposedId};
use domain::ids::{StepId, TreeId};
use domain::records::Life;
use domain::roadmap::Roadmap;
use sync_core::id::{AccountId, RecordId, ScopeKey};
use sync_core::json::Json;
use sync_server::errors::RuleError;
use sync_server::ports::product::{
    CommandCall, CommandOutcome, Declared, IdState, Locked, Replay, WriteEntry,
};
use sync_server::ports::store::Stored;
use sync_server::refusal::{Refusal, RefusalCode};

use crate::codec::{RecordCodec, RoadmapType};
use crate::discovery::{Discovery, OwnerReads};
use crate::errors::WireRefusals;
use crate::held::HeldRows;

// `roadmap.createSubtree`: plants a subtree under a step, or answers the subtree the step already owns.
pub struct CreateSubtree<O> {
    codec: Arc<RecordCodec>,
    discovery: Arc<Discovery<O>>,
    refusals: Arc<WireRefusals>,
}

impl<O> CreateSubtree<O> {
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

    // The proposed subtree, the branch the step owns, and the holder while it stands.
    pub async fn reached<T>(
        &self,
        planting: &Planting,
        owner: &AccountId,
        storage: &mut T,
    ) -> Result<BTreeSet<ScopeKey>, RuleError>
    where
        O: OwnerReads<T>,
    {
        let trees = self.discovery.find_trees(storage, owner).await?;
        let branches = Branches::new(trees.iter().collect());

        let mut scopes = BTreeSet::from([self.codec.tree_scope(planting.subtree())]);
        let holder = branches.tree(planting.tree()).filter(|tree| Life::present(*tree));
        scopes.extend(holder.map(|holder| self.codec.tree_scope(holder.id())));
        scopes.extend(self.discovery.branch(&branches, &planting.place()));
        Ok(scopes)
    }

    // The scopes the call reaches, replayed or run: `reached` with the holder and its owner's overlay.
    pub async fn find_scopes<T>(
        &self,
        planting: &Planting,
        owner: &AccountId,
        storage: &mut T,
    ) -> Result<Declared, RuleError>
    where
        O: OwnerReads<T>,
    {
        let mut scopes = self.reached(planting, owner, storage).await?;
        scopes.insert(self.codec.tree_scope(planting.tree()));
        scopes.insert(self.codec.overlay_scope(owner, planting.tree()));
        Ok(Declared::new(scopes))
    }

    // Step 1, the replay rule, before any guard: the subtree the step already owns answers, the step revived where it
    // is dead.
    pub async fn find_replay<T, L: Locked<T>>(
        &self,
        call: &CommandCall<'_>,
        locked: &mut L,
    ) -> Result<Option<Replay>, RuleError>
    where
        O: OwnerReads<T>,
    {
        let planting = self.planting(call.args())?;
        let owner = call.intent().caller();

        let trees = self.discovery.find_trees(locked.storage(), owner).await?;
        let place = planting.place();
        let steps = self.discovery.find_step(locked.storage(), owner, &place).await?;
        let rows = HeldRows::new().with_stored(&self.codec.tree_scope(planting.tree()), steps);
        let held = rows.stored(&self.codec)?;
        let step = held.roadmap(planting.tree()).and_then(|holder| holder.step(planting.step()));
        let Some(replayed) = planting.replay(&trees, step) else {
            return Ok(None);
        };

        let own = locked.own_scope();
        let owned = RecordId::named(&replayed.owned().text());
        let tree_type = self.codec.type_decl(RoadmapType::Tree).id();
        let stored = locked.find_stored(&own, tree_type, slice::from_ref(&owned)).await?;
        let Some(owned) = stored.iter().find_map(Stored::alive_row) else {
            unreachable!("discovery read the owned tree alive under the owner's gate");
        };

        let called = RecordId::named(&planting.subtree().text());
        let write = WriteEntry::resolved(owned, &called);
        let effects = self.codec.command_effects(replayed.changes(), own.key(), rows.stamps());
        let outcome = CommandOutcome::new(effects, vec![write], None);
        let declared = self.find_scopes(&planting, owner, locked.storage()).await?;
        Ok(Some(Replay::new(declared, outcome)))
    }

    pub async fn declare<T, L: Locked<T>>(
        &self,
        call: &CommandCall<'_>,
        locked: &mut L,
    ) -> Result<Declared, RuleError>
    where
        O: OwnerReads<T>,
    {
        let planting = self.planting(call.args())?;
        let owner = call.intent().caller();

        self.find_scopes(&planting, owner, locked.storage()).await
    }

    pub async fn run<T, L: Locked<T>>(
        &self,
        call: &CommandCall<'_>,
        locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        let planting = self.planting(call.args())?;
        let owner = call.intent().caller();

        let step = RecordId::named(planting.step().as_str());
        let overlay = locked.declared(&self.codec.overlay_scope(owner, planting.tree()))?;
        let pointer_type = self.codec.type_decl(RoadmapType::Pointer).id();
        let pointers = locked.find_stored(&overlay, pointer_type, slice::from_ref(&step)).await?;
        let rows = HeldRows::new().with_found(overlay.key(), pointers);

        let (rows, proposed) = self.find_holder(&planting, rows, locked).await?;
        let held = rows.stored(&self.codec)?;
        let holder = held.roadmap(planting.tree());
        let empty = Roadmap::empty(planting.tree());

        let changes = planting
            .create(holder.unwrap_or(&empty), proposed)
            .map_err(|refusal| self.refusals.command_refusal(&refusal))?;

        let account = self.codec.account_scope(owner);
        let effects = self.codec.command_effects(&changes, &account, rows.stamps());
        let write = self.codec.planted_writes(&changes);
        Ok(CommandOutcome::new(effects, write, None))
    }

    // Steps 5 and 6 read the holder's meta and step, and whether the proposed id names any record.
    pub async fn find_holder<T, L: Locked<T>>(
        &self,
        planting: &Planting,
        rows: HeldRows,
        locked: &mut L,
    ) -> Result<(HeldRows, ProposedId), RuleError> {
        let holder = locked.declared(&self.codec.tree_scope(planting.tree()))?;
        let step = RecordId::named(planting.step().as_str());
        let node_type = self.codec.type_decl(RoadmapType::Node).id();
        let steps = locked.find_stored(&holder, node_type, slice::from_ref(&step)).await?;
        let meta = RecordId::named("meta");
        let meta_type = self.codec.type_decl(RoadmapType::Meta).id();
        let metas = locked.find_stored(&holder, meta_type, slice::from_ref(&meta)).await?;
        let rows = rows.with_found(holder.key(), steps).with_found(holder.key(), metas);

        let own = locked.own_scope();
        let subtree = RecordId::named(&planting.subtree().text());
        let tree_decl = self.codec.type_decl(RoadmapType::Tree);
        let states = locked.find_id_states(&own, tree_decl, slice::from_ref(&subtree)).await?;
        let proposed = match states.values().all(|state| matches!(state, IdState::None)) {
            true => ProposedId::Free,
            false => ProposedId::Taken,
        };

        Ok((rows, proposed))
    }
}

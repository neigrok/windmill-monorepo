use std::collections::{BTreeMap, BTreeSet};
use std::slice;
use std::sync::Arc;

use domain::branches::Branches;
use domain::ids::{StepId, TreeId};
use domain::plans::planned::BornLegend;
use domain::records::{Meta, Parent};
use domain::roadmap::Roadmap;
use domain::rules::writes::subtree_depth;
use sync_core::id::{AccountId, RecordId, ScopeKey};
use sync_core::json::Json;
use sync_core::record::LifeState;
use sync_server::errors::RuleError;
use sync_server::ports::product::{
    CommandCall, CommandDelta, CommandOutcome, Declared, Effects, IdState, Locked, ServerDelta,
    WriteEntry, WriteStamp,
};
use sync_server::ports::store::Stored;
use sync_server::refusal::{Refusal, RefusalCode};

use crate::codec::{RecordCodec, RoadmapType, visibility_name};
use crate::discovery::{Discovery, OwnerReads};
use crate::errors::WireRefusals;

// Where a subtree is planted: the holder `tree` under `root`, its `step`, and the `subtree` the caller proposes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Planting {
    tree: TreeId,
    root: TreeId,
    step: StepId,
    subtree: TreeId,
}

impl Planting {
    pub fn new(args: &Json) -> Result<Self, Refusal> {
        let tree =
            |name: &str| args.get(name).and_then(Json::as_str).and_then(|id| TreeId::new(id).ok());
        let step = args.get("step").and_then(Json::as_str).and_then(|id| StepId::new(id).ok());
        let (Some(tree), Some(root), Some(step), Some(subtree)) =
            (tree("tree"), tree("root"), step, tree("subtree"))
        else {
            return Err(Refusal::new(RefusalCode::Invalid));
        };

        Ok(Self {
            tree,
            root,
            step,
            subtree,
        })
    }

    pub fn tree(&self) -> TreeId {
        self.tree
    }

    pub fn root(&self) -> TreeId {
        self.root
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

    // The holder, the proposed subtree, the owner's overlay of the holder, and the branch the step owns.
    pub async fn reached<T, L: Locked<T>>(
        &self,
        planting: &Planting,
        owner: &AccountId,
        with_overlay: bool,
        locked: &mut L,
    ) -> Result<Declared, RuleError>
    where
        O: OwnerReads<T>,
    {
        let trees = self.discovery.find_trees(locked.storage(), owner).await?;
        let branches = Branches::new(trees.iter().collect());

        let mut scopes = BTreeSet::from([
            self.codec.tree_scope(planting.tree()),
            self.codec.tree_scope(planting.subtree()),
        ]);
        if with_overlay {
            scopes.insert(self.codec.overlay_scope(owner, planting.tree()));
        }
        scopes.extend(self.discovery.branch(&branches, &planting.place()));
        Ok(Declared::new(scopes))
    }

    pub async fn declare<T, L: Locked<T>>(
        &self,
        call: &CommandCall<'_>,
        locked: &mut L,
    ) -> Result<Declared, RuleError>
    where
        O: OwnerReads<T>,
    {
        let planting = Planting::new(call.args())?;
        self.reached(&planting, call.intent().caller(), true, locked).await
    }

    pub async fn run<T, L: Locked<T>>(
        &self,
        call: &CommandCall<'_>,
        locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        let planting = Planting::new(call.args())?;
        let owner = call.intent().caller();

        if let Some(owned) = self.answer_owned(&planting, locked).await? {
            return Ok(owned);
        }

        let overlay = self.codec.overlay_scope(owner, planting.tree());
        self.plant(&planting, owner, Some(&overlay), locked).await
    }

    // Step 1, the replay rule: the subtree the step owns answers, the step revived when dead. It is read once the
    // holder is locked, which a replay found before the locks could not read.
    pub async fn answer_owned<T, L: Locked<T>>(
        &self,
        planting: &Planting,
        locked: &mut L,
    ) -> Result<Option<CommandOutcome>, RuleError> {
        let own = locked.own_scope();
        let account = locked.find_alive_rows(&own).await?;
        let tree_type = self.codec.type_decl(RoadmapType::Tree).id();
        let mut owned = BTreeMap::new();
        for row in &account {
            if row.record().type_decl().id() != tree_type {
                continue;
            }
            let address = self.codec.address(own.key(), RoadmapType::Tree, row.id());
            let tree = self.codec.tree(&address, row.record().lattices())?;
            if tree.parent() == Some(&planting.place()) {
                owned.insert(tree.id(), row);
            }
        }
        let Some((_, owned)) = owned.first_key_value() else {
            return Ok(None);
        };

        let holder = locked.declared(&self.codec.tree_scope(planting.tree()))?;
        let step_id = RecordId::named(planting.step().as_str());
        let node_type = self.codec.type_decl(RoadmapType::Node).id();
        let stored = locked.find_stored(&holder, node_type, slice::from_ref(&step_id)).await?;
        let mut effects = Effects::new();
        if let Some(Stored::Row(step)) = stored.first().filter(|step| !step.record().is_alive()) {
            let revived = self.revived(step);
            effects.push(holder.key().clone(), CommandDelta::new(revived));
        }

        let called = RecordId::named(&planting.subtree().text());
        let write = WriteEntry::resolved(owned, &called);
        Ok(Some(CommandOutcome::new(effects, vec![write], None)))
    }

    // Steps 2 to 6 of the command, which `roadmap.redoCreateSubtree` shares without the overlay's pointer.
    pub async fn plant<T, L: Locked<T>>(
        &self,
        planting: &Planting,
        owner: &AccountId,
        overlay: Option<&ScopeKey>,
        locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        let holder_scope = locked.declared(&self.codec.tree_scope(planting.tree()))?;
        let step_id = RecordId::named(planting.step().as_str());
        let node_type = self.codec.type_decl(RoadmapType::Node).id();
        let stored =
            locked.find_stored(&holder_scope, node_type, slice::from_ref(&step_id)).await?;
        let Some(Stored::Row(step_row)) = stored.into_iter().next() else {
            return Err(Refusal::new(RefusalCode::UnknownRecord).into());
        };

        let meta_type = self.codec.type_decl(RoadmapType::Meta).id();
        let meta_id = RecordId::named("meta");
        let metas = locked.find_stored(&holder_scope, meta_type, slice::from_ref(&meta_id)).await?;
        let mut meta = None;
        for stored in &metas {
            if let Stored::Row(row) = stored {
                let address = self.codec.address(holder_scope.key(), RoadmapType::Meta, &meta_id);
                meta = Some(self.codec.meta(&address, row.record().lattices())?);
            }
        }
        let mut pointers = Vec::new();
        if let Some(overlay) = overlay {
            let overlay = locked.declared(overlay)?;
            let pointer_type = self.codec.type_decl(RoadmapType::Pointer).id();
            let stored =
                locked.find_stored(&overlay, pointer_type, slice::from_ref(&step_id)).await?;
            for stored in &stored {
                if let Stored::Row(row) = stored {
                    let address = self.codec.address(overlay.key(), RoadmapType::Pointer, &step_id);
                    pointers.extend(self.codec.pointer(&address, row.record().lattices())?);
                }
            }
        }
        let step_address = self.codec.address(holder_scope.key(), RoadmapType::Node, &step_id);
        let step = self.codec.step(&step_address, step_row.record().lattices())?;
        let holder = Roadmap::new(
            planting.tree(),
            meta,
            vec![step],
            Vec::new(),
            Vec::new(),
            Vec::new(),
            pointers,
        );
        let Ok(holder) = holder else {
            unreachable!("one step and at most one pointer of it");
        };

        let depth = subtree_depth(&holder, planting.step())
            .map_err(|refusal| self.refusals.refusal(&refusal))?;
        let held_root = holder.meta().and_then(Meta::root).unwrap_or(planting.tree());
        if planting.root() != held_root {
            return Err(Refusal::new(RefusalCode::Invalid).into());
        }
        let account = self.codec.account_scope(owner);
        let own = locked.declared(&account)?;
        let subtree_id = RecordId::named(&planting.subtree().text());
        let tree_decl = self.codec.type_decl(RoadmapType::Tree);
        let states = locked.find_id_states(&own, tree_decl, slice::from_ref(&subtree_id)).await?;
        let free = states.values().all(|state| matches!(state, IdState::None));
        if !free {
            return Err(Refusal::new(RefusalCode::IdTaken).into());
        }

        let reach = holder.meta().map_or(domain::records::Visibility::Private, Meta::reach);
        let place = self.codec.place(&planting.place());
        let mut effects = Effects::new();

        let planted = ServerDelta::new(Arc::clone(tree_decl), subtree_id.clone())
            .with_born(WriteStamp::Minted)
            .with_life(LifeState::Alive, WriteStamp::Minted);
        let planted = self.codec.register(planted, RoadmapType::Tree, "parent", place.clone());
        effects.push(account, CommandDelta::new(planted));

        let subtree_scope = self.codec.tree_scope(planting.subtree());
        let meta = ServerDelta::new(Arc::clone(self.codec.type_decl(RoadmapType::Meta)), meta_id);
        let root = Json::String(planting.root().text().into());
        let depth = Json::Number(sync_core::number::Number::count(depth as u64));
        let reach = Json::String(visibility_name(reach).into());
        let meta = [
            ("root", root),
            ("parent", place),
            ("depth", depth),
            ("reach", reach),
        ]
        .into_iter()
        .fold(meta, |meta, (name, value)| {
            self.codec.register(meta, RoadmapType::Meta, name, value)
        });
        effects.push(subtree_scope.clone(), CommandDelta::new(meta));
        for kind in BornLegend::genesis().kind_writes().kinds().writes() {
            effects.push(
                subtree_scope.clone(),
                CommandDelta::new(self.codec.planted_kind(kind.record())),
            );
        }

        let branch = match step_row.record().is_alive() {
            true => self.codec.existing(RoadmapType::Node, &step_row),
            false => self.revived(&step_row),
        };
        let subtree_text = Json::String(planting.subtree().text().into());
        let branch = self.codec.register(branch, RoadmapType::Node, "branch", subtree_text);
        effects.push(holder_scope.key().clone(), CommandDelta::new(branch));

        let parent = self.codec.field(RoadmapType::Tree, "parent");
        let written = WriteEntry::new(Arc::clone(tree_decl), subtree_id)
            .with_born(WriteStamp::Minted)
            .with_field(parent, WriteStamp::Minted)?;
        Ok(CommandOutcome::new(effects, vec![written], None))
    }

    // A step's revival at the server stamp, its stored born beside it.
    pub fn revived(&self, step: &sync_core::row::Row) -> ServerDelta {
        let delta = self.codec.existing(RoadmapType::Node, step);
        delta.with_life(LifeState::Alive, WriteStamp::Minted)
    }
}

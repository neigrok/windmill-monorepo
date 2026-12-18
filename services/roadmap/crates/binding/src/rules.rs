use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use domain::branches::Branches;
use domain::ids::{AccountId as DomainAccount, MessageId, StepId, TreeId};
use domain::intent::{AccountWrites, Origin as DomainOrigin, OverlayRecord, RoadmapWrites, Writes};
use domain::records::Parent;
use domain::rules::consequences::{Consequences, Seat, Written};
use sync_core::id::{ScopeKey, ScopePlace};
use sync_core::record::LifeState;
use sync_core::versions::Slot;
use sync_server::errors::RuleError;
use sync_server::ports::product::{
    Change, Declared, Effects, IntentView, Locked, Origin, Rules, ServerDelta,
};

use crate::codec::{RecordCodec, RoadmapType};
use crate::discovery::{Discovery, OwnerReads};
use crate::errors::{CodecError, WireRefusals};
use crate::held::HeldRows;

// Roadmap's rules: discovery names the scopes its consequences reach, and the check asks the domain for them.
pub struct RoadmapRules<O> {
    codec: Arc<RecordCodec>,
    discovery: Arc<Discovery<O>>,
    refusals: Arc<WireRefusals>,
}

impl<O> RoadmapRules<O> {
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

    // The trees whose records an intent's deltas kill.
    pub fn dying_trees(&self, intent: &IntentView<'_>) -> Result<Vec<TreeId>, CodecError> {
        let mut dying = Vec::new();
        for delta in intent.deltas() {
            let is_tree = self.codec.roadmap_type(delta.type_decl()) == RoadmapType::Tree;
            let dies = delta.life().is_some_and(|life| *life.value() == LifeState::Dead);
            if is_tree && dies {
                let address = self.codec.address(intent.scope(), RoadmapType::Tree, delta.id());
                dying.push(self.codec.tree_id(&address)?);
            }
        }
        Ok(dying)
    }

    // Whether a tree intent writes or restores its meta's visibility.
    pub fn writes_visibility(&self, intent: &IntentView<'_>) -> bool {
        let visibility = self.codec.field(RoadmapType::Meta, "visibility");
        let by_delta = intent.deltas().iter().any(|delta| {
            let is_meta = self.codec.roadmap_type(delta.type_decl()) == RoadmapType::Meta;
            is_meta && delta.register_stamp(visibility).is_some()
        });
        let meta = self.codec.type_decl(RoadmapType::Meta).id();
        let by_restore = intent.restorable_slots().iter().any(|(key, slot)| {
            key.type_id() == meta && *slot == Slot::Field(Box::from("visibility"))
        });
        by_delta || by_restore
    }

    // The steps whose lives a tree intent writes or restores.
    pub fn living_steps(&self, intent: &IntentView<'_>) -> Result<Vec<StepId>, CodecError> {
        let node = self.codec.type_decl(RoadmapType::Node).id();
        let mut steps = Vec::new();
        for delta in intent.deltas() {
            let is_node = delta.type_decl().id() == node;
            if is_node && delta.life().is_some() {
                let address = self.codec.address(intent.scope(), RoadmapType::Node, delta.id());
                steps.push(self.codec.step_id(&address)?);
            }
        }
        for (key, slot) in intent.restorable_slots() {
            let whole_or_life = match slot {
                Slot::Life | Slot::Born => true,
                Slot::Field(_) | Slot::Text(_) => false,
            };
            if key.type_id() == node && whole_or_life {
                let address = self.codec.address(intent.scope(), RoadmapType::Node, key.id());
                steps.push(self.codec.step_id(&address)?);
            }
        }
        Ok(steps)
    }

    // What the intent's own deltas wrote, as the domain reads writes.
    pub fn written(&self, intent: &IntentView<'_>, seat: &Seat) -> Result<Written, CodecError> {
        let mut account = AccountWrites::default();
        let mut roadmap = RoadmapWrites::default();
        let mut overlay_records = Vec::new();
        let mut messages: BTreeMap<MessageId, Vec<domain::intent::MessageRegister>> =
            BTreeMap::new();
        for delta in intent.deltas() {
            let roadmap_type = self.codec.roadmap_type(delta.type_decl());
            let address = self.codec.address(intent.scope(), roadmap_type, delta.id());
            match roadmap_type {
                RoadmapType::Tree => account.add_tree(self.codec.tree_write(&address, delta)?),
                RoadmapType::Meta => roadmap.add_meta(self.codec.meta_write(&address, delta)?),
                RoadmapType::Node => roadmap.add_step(self.codec.step_write(&address, delta)?),
                RoadmapType::Kind => roadmap.add_kind(self.codec.kind_write(&address, delta)?),
                RoadmapType::CoachMessage => {
                    let message = self.codec.minted(&address, MessageId::new)?;
                    let registers = self.codec.message_registers(delta);
                    messages.entry(message).or_default().extend(registers);
                }
                RoadmapType::Progress
                | RoadmapType::Pointer
                | RoadmapType::Subtask
                | RoadmapType::StepLink
                | RoadmapType::StepNote => {
                    let record: Option<OverlayRecord> = roadmap_type.overlay_record();
                    overlay_records.extend(record);
                }
                RoadmapType::Folder
                | RoadmapType::Edge
                | RoadmapType::CoachThread
                | RoadmapType::CoachProposal
                | RoadmapType::CoachWriteFate => {}
            }
        }

        let writes = match seat {
            Seat::Account => Writes::default().with_account(account),
            Seat::Roadmap(tree) => Writes::new(*tree, roadmap, Default::default()),
            Seat::Overlay { .. } => Writes::default(),
        };
        Ok(Written::new(writes, overlay_records, messages))
    }
}

impl<T: Send, O: OwnerReads<T>> Rules<T> for RoadmapRules<O> {
    async fn declare<L: Locked<T>>(
        &self,
        intent: &IntentView<'_>,
        locked: &mut L,
    ) -> Result<Declared, RuleError> {
        let owner = intent.caller();
        let account = self.codec.account_scope(owner);
        match intent.scope().place() {
            ScopePlace::Tree(_) => {
                let Some(tree) = self.codec.place_tree(intent.scope()) else {
                    return Ok(Declared::default());
                };
                let visible = self.writes_visibility(intent);
                let living = self.living_steps(intent)?;
                if !visible && living.is_empty() {
                    return Ok(Declared::default());
                }

                let trees = self.discovery.find_trees(locked.storage(), owner).await?;
                let branches = Branches::new(trees.iter().collect());
                let mut scopes = BTreeSet::from([account]);
                if visible {
                    scopes.extend(self.discovery.under(&branches, tree));
                }
                for step in living {
                    scopes.extend(self.discovery.branch(&branches, &Parent::new(tree, step)));
                }
                Ok(Declared::new(scopes))
            }
            ScopePlace::Product { .. } => {
                let dying = self.dying_trees(intent)?;
                if dying.is_empty() {
                    return Ok(Declared::default());
                }

                let trees = self.discovery.find_trees(locked.storage(), owner).await?;
                let openers = self
                    .discovery
                    .find_openers(locked.storage(), owner, &trees, &dying, None)
                    .await?;
                Ok(Declared::new(
                    self.discovery.opener_scopes(owner, &trees, &openers),
                ))
            }
            ScopePlace::Overlay { .. } => Ok(Declared::default()),
        }
    }

    async fn check<L: Locked<T>>(
        &self,
        intent: &IntentView<'_>,
        joined: &[Change],
        locked: &mut L,
    ) -> Result<Effects<ServerDelta>, RuleError> {
        let owner = intent.caller();
        let account = self.codec.account_scope(owner);
        let writer = DomainAccount::new(owner.as_str());
        let origin = match intent.origin() {
            Origin::Replica { .. } => DomainOrigin::Replica,
            Origin::Server { .. } => DomainOrigin::Server,
        };

        let mut rows = HeldRows::new();
        let seat = match intent.scope().place() {
            ScopePlace::Product { .. } => {
                let own = locked.own_scope();
                rows = rows.with_stored(&account, locked.find_alive_rows(&own).await?);

                let dying = self.dying_trees(intent)?;
                let commanded = joined.iter().filter(|change| {
                    let is_tree = self.codec.roadmap_type(change.after().record().type_decl())
                        == RoadmapType::Tree;
                    is_tree && !change.after().record().is_alive()
                });
                let mut dying_all = dying;
                for change in commanded {
                    let address =
                        self.codec.address(change.scope(), RoadmapType::Tree, change.after().id());
                    dying_all.push(self.codec.tree_id(&address)?);
                }
                if !dying_all.is_empty() {
                    let trees = self.discovery.find_trees(locked.storage(), owner).await?;
                    let openers = self
                        .discovery
                        .find_openers(locked.storage(), owner, &trees, &dying_all, None)
                        .await?;
                    for opener in &openers {
                        let overlay = self.codec.overlay_scope(owner, opener.tree());
                        let tree = self.codec.tree_scope(opener.tree());
                        for scope in [overlay, tree] {
                            let declared = locked.declared(&scope)?;
                            rows =
                                rows.with_stored(&scope, locked.find_alive_rows(&declared).await?);
                        }
                    }
                }
                Seat::Account
            }
            ScopePlace::Tree(_) => {
                let Some(tree) = self.codec.place_tree(intent.scope()) else {
                    return Ok(Effects::new());
                };
                let own = locked.own_scope();
                rows = rows.with_stored(intent.scope(), locked.find_alive_rows(&own).await?);

                let visible = self.writes_visibility(intent);
                let living = self.living_steps(intent)?;
                if visible || !living.is_empty() {
                    let declared = locked.declared(&account)?;
                    rows = rows.with_stored(&account, locked.find_alive_rows(&declared).await?);

                    let trees = self.discovery.find_trees(locked.storage(), owner).await?;
                    let branches = Branches::new(trees.iter().collect());
                    let mut reached = BTreeSet::new();
                    if visible {
                        reached.extend(self.discovery.under(&branches, tree));
                    }
                    for step in &living {
                        reached.extend(
                            self.discovery.branch(&branches, &Parent::new(tree, step.clone())),
                        );
                    }
                    for scope in reached {
                        let declared = locked.declared(&scope)?;
                        rows = rows.with_stored(&scope, locked.find_alive_rows(&declared).await?);
                    }
                }
                Seat::Roadmap(tree)
            }
            ScopePlace::Overlay { tree, .. } => {
                let Some(domain_tree) = self.codec.place_tree(intent.scope()) else {
                    return Ok(Effects::new());
                };
                let readable = locked.readable(&tree)?;
                let Some(head) = locked.head(&readable) else {
                    return Ok(Effects::new());
                };
                Seat::Overlay {
                    tree: domain_tree,
                    owner: DomainAccount::new(head.owner().as_str()),
                }
            }
        };

        let mut loaded: BTreeSet<ScopeKey> =
            BTreeSet::from([intent.scope().clone(), account.clone()]);
        let changed_trees = joined.iter().map(Change::scope).filter(|scope| match scope.place() {
            ScopePlace::Tree(_) => true,
            ScopePlace::Product { .. } | ScopePlace::Overlay { .. } => false,
        });
        let mut reached: BTreeSet<ScopeKey> = changed_trees.cloned().collect();
        let node = self.codec.type_decl(RoadmapType::Node).id();
        let flipped: Vec<&Change> = joined
            .iter()
            .filter(|change| change.after().record().type_decl().id() == node)
            .filter(|change| {
                let before = change.before().is_some_and(|row| row.record().is_alive());
                before != change.after().record().is_alive()
            })
            .collect();
        if !flipped.is_empty() {
            let trees = self.discovery.find_trees(locked.storage(), owner).await?;
            let branches = Branches::new(trees.iter().collect());
            for change in flipped {
                let Some(tree) = self.codec.place_tree(change.scope()) else {
                    continue;
                };
                let address =
                    self.codec.address(change.scope(), RoadmapType::Node, change.after().id());
                let place = Parent::new(tree, self.codec.step_id(&address)?);
                reached.extend(self.discovery.branch(&branches, &place));
            }
        }
        for scope in reached {
            if loaded.insert(scope.clone()) {
                let declared = locked.declared(&scope)?;
                rows = rows.with_stored(&scope, locked.find_alive_rows(&declared).await?);
            }
        }

        let rows = rows.with_changes(joined);
        let stored = rows.stored(&self.codec)?;
        let after = rows.joined(&self.codec)?;
        let written = self.written(intent, &seat)?;

        let settled = Consequences::new(origin, &writer, &seat, &stored, after, &written).settle();
        let changes =
            settled.map_err(|refusal| RuleError::Refused(self.refusals.refusal(&refusal)))?;
        Ok(self.codec.encode(&changes, &account, rows.borns()))
    }
}

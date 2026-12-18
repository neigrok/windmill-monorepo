use std::collections::{BTreeMap, BTreeSet};
use std::slice;
use std::sync::Arc;

use domain::branches::Branches;
use domain::ids::{AccountId as DomainAccount, MessageId, StepId, TreeId};
use domain::intent::{
    AccountWrites, MessageRegister, Origin as DomainOrigin, OverlayWrites, RoadmapWrites, Writes,
};
use domain::records::{Parent, Tree};
use domain::rules::consequences::{Consequences, Joined, Seat, Written};
use sync_core::id::{RecordId, RecordKey, ScopePlace};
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

    // What the intent's own deltas wrote, as the domain reads writes, and the records it joined that a rule reads, in
    // the order it joined them.
    pub fn written(
        &self,
        intent: &IntentView<'_>,
        joined: &[Change],
        seat: &Seat,
    ) -> Result<Written, CodecError> {
        let mut account = AccountWrites::default();
        let mut roadmap = RoadmapWrites::default();
        let mut messages: BTreeMap<MessageId, Vec<MessageRegister>> = BTreeMap::new();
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
                RoadmapType::Folder
                | RoadmapType::Edge
                | RoadmapType::Progress
                | RoadmapType::Pointer
                | RoadmapType::Subtask
                | RoadmapType::StepLink
                | RoadmapType::StepNote
                | RoadmapType::CoachThread
                | RoadmapType::CoachProposal
                | RoadmapType::CoachWriteFate => {}
            }
        }

        let mut order = Vec::new();
        for change in joined {
            let after = change.after();
            let roadmap_type = self.codec.roadmap_type(after.record().type_decl());
            let address = self.codec.address(change.scope(), roadmap_type, after.id());
            let ruled = match roadmap_type {
                RoadmapType::Tree => Some(Joined::Tree(self.codec.tree_id(&address)?)),
                RoadmapType::Meta => Some(Joined::Meta(self.codec.held_tree(change.scope()))),
                RoadmapType::CoachMessage => Some(Joined::Message(
                    self.codec.minted(&address, MessageId::new)?,
                )),
                RoadmapType::Progress
                | RoadmapType::Pointer
                | RoadmapType::Subtask
                | RoadmapType::StepLink
                | RoadmapType::StepNote => roadmap_type.overlay_record().map(Joined::Overlay),
                RoadmapType::Folder
                | RoadmapType::Node
                | RoadmapType::Edge
                | RoadmapType::Kind
                | RoadmapType::CoachThread
                | RoadmapType::CoachProposal
                | RoadmapType::CoachWriteFate => None,
            };
            order.extend(ruled);
        }

        let writes = match seat {
            Seat::Account => Writes::default().with_account(account),
            Seat::Roadmap(tree) => Writes::new(*tree, roadmap, OverlayWrites::default()),
            Seat::Overlay { .. } => Writes::default(),
        };
        Ok(Written::new(writes, order, messages))
    }

    // Each scope's meta, and the step each of these trees hangs from where its holder is among them.
    pub async fn find_reached<T, L: Locked<T>>(
        &self,
        branches: &Branches,
        reached: &BTreeSet<TreeId>,
        rows: HeldRows,
        locked: &mut L,
    ) -> Result<HeldRows, RuleError> {
        let meta = RecordId::named("meta");
        let meta_type = self.codec.type_decl(RoadmapType::Meta).id();
        let node_type = self.codec.type_decl(RoadmapType::Node).id();

        let mut rows = rows;
        for &tree in reached {
            let scope = locked.declared(&self.codec.tree_scope(tree))?;
            let metas = locked.find_stored(&scope, meta_type, slice::from_ref(&meta)).await?;
            rows = rows.with_found(scope.key(), metas);

            let place = branches.tree(tree).and_then(Tree::parent);
            let Some(place) = place.filter(|place| reached.contains(&place.tree())) else {
                continue;
            };
            let holder = locked.declared(&self.codec.tree_scope(place.tree()))?;
            let step = RecordId::named(place.step().as_str());
            let steps = locked.find_stored(&holder, node_type, slice::from_ref(&step)).await?;
            rows = rows.with_found(holder.key(), steps);
        }
        Ok(rows)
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
            ScopePlace::Tree(tree) => {
                let tree = self.codec.domain_tree(&tree);
                let visible = self.codec.writes_visibility(intent);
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

        let joined_type =
            |change: &Change| self.codec.roadmap_type(change.after().record().type_decl());
        let died = |change: &&Change| {
            let before = change.before().is_some_and(|row| row.record().is_alive());
            before && !change.after().record().is_alive()
        };

        let mut rows = HeldRows::new();
        let changed_trees = joined.iter().map(Change::scope).filter(|scope| match scope.place() {
            ScopePlace::Tree(_) => true,
            ScopePlace::Product { .. } | ScopePlace::Overlay { .. } => false,
        });
        let meta = RecordId::named("meta");
        let meta_type = self.codec.type_decl(RoadmapType::Meta).id();
        for scope in changed_trees.collect::<BTreeSet<_>>() {
            let scope = locked.declared(scope)?;
            let metas = locked.find_stored(&scope, meta_type, slice::from_ref(&meta)).await?;
            rows = rows.with_found(scope.key(), metas);
        }

        let seat = match intent.scope().place() {
            ScopePlace::Product { .. } => {
                let own = locked.own_scope();
                let trees_change =
                    joined.iter().any(|change| joined_type(change) == RoadmapType::Tree);
                let threads_end = joined
                    .iter()
                    .filter(died)
                    .any(|change| joined_type(change) == RoadmapType::CoachThread);
                if trees_change || threads_end {
                    rows = rows.with_stored(&account, locked.find_alive_rows(&own).await?);
                }

                let message = self.codec.type_decl(RoadmapType::CoachMessage).id();
                let ended_messages: Vec<_> = joined
                    .iter()
                    .filter(died)
                    .filter(|change| joined_type(change) == RoadmapType::CoachMessage)
                    .map(|change| {
                        let key = RecordKey::new(message, change.after().id().clone());
                        (locked.own_scope(), key)
                    })
                    .collect();
                if !ended_messages.is_empty() {
                    let write_fate = self.codec.type_decl(RoadmapType::CoachWriteFate).id();
                    let fates = locked.find_children(&ended_messages, write_fate).await?;
                    rows = rows.with_stored(&account, fates.into_values().collect());
                }

                let mut dying = self.dying_trees(intent)?;
                for change in
                    joined.iter().filter(|change| joined_type(change) == RoadmapType::Tree)
                {
                    if !change.after().record().is_alive() {
                        let address = self.codec.address(
                            change.scope(),
                            RoadmapType::Tree,
                            change.after().id(),
                        );
                        dying.push(self.codec.tree_id(&address)?);
                    }
                }
                if !dying.is_empty() {
                    let trees = self.discovery.find_trees(locked.storage(), owner).await?;
                    let openers =
                        self.discovery.find_openers(locked.storage(), owner, &trees, &dying, None);
                    for opener in openers.await? {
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
            ScopePlace::Tree(tree) => {
                let tree = self.codec.domain_tree(&tree);
                let own = locked.own_scope();
                let metas = locked.find_stored(&own, meta_type, slice::from_ref(&meta)).await?;
                rows = rows.with_found(own.key(), metas);
                Seat::Roadmap(tree)
            }
            ScopePlace::Overlay { tree, .. } => {
                let domain_tree = self.codec.domain_tree(&tree);
                let readable = locked.readable(&tree)?;
                let Some(head) = locked.head(&readable) else {
                    unreachable!("a readable tree has a head");
                };
                Seat::Overlay {
                    tree: domain_tree,
                    owner: DomainAccount::new(head.owner().as_str()),
                }
            }
        };

        let mut places = Vec::new();
        let mut republished = None;
        if let Seat::Roadmap(tree) = seat {
            let living = self.living_steps(intent)?;
            places.extend(living.into_iter().map(|step| Parent::new(tree, step)));
            republished = self.codec.writes_visibility(intent).then_some(tree);
        }
        for change in joined.iter().filter(|change| joined_type(change) == RoadmapType::Node) {
            let before = change.before().is_some_and(|row| row.record().is_alive());
            if before != change.after().record().is_alive() {
                let address =
                    self.codec.address(change.scope(), RoadmapType::Node, change.after().id());
                places.push(Parent::new(
                    self.codec.held_tree(change.scope()),
                    self.codec.step_id(&address)?,
                ));
            }
        }
        if republished.is_some() || !places.is_empty() {
            let tree_rows = self.discovery.find_tree_rows(locked.storage(), owner).await?;
            let trees = self.discovery.find_trees(locked.storage(), owner).await?;
            let branches = Branches::new(trees.iter().collect());
            rows = rows.with_stored(&account, tree_rows);

            let under = republished
                .into_iter()
                .flat_map(|tree| [tree].into_iter().chain(branches.under(tree)));
            let hanging = places
                .iter()
                .flat_map(|place| [place.tree()].into_iter().chain(branches.hanging_from(place)));
            let reached: BTreeSet<TreeId> = under.chain(hanging).collect();
            rows = self.find_reached(&branches, &reached, rows, locked).await?;
        }

        let rows = rows.with_changes(joined);
        let stored = rows.stored(&self.codec)?;
        let after = rows.joined(&self.codec)?;
        let written = self.written(intent, joined, &seat)?;

        let settled = Consequences::new(origin, &writer, &seat, &stored, after, &written).settle();
        let changes =
            settled.map_err(|refusal| RuleError::Refused(self.refusals.refusal(&refusal)))?;
        Ok(self.codec.encode(&changes, &account, rows.stamps()))
    }
}

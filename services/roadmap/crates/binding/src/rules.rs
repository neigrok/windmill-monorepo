use std::collections::{BTreeMap, BTreeSet};
use std::slice;
use std::sync::Arc;

use domain::branches::Branches;
use domain::ids::{AccountId as DomainAccount, MessageId, TreeId};
use domain::intent::{
    AccountWrites, MessageRegister, Origin as DomainOrigin, OverlayWrites, RoadmapWrites, Writes,
};
use domain::records::{Parent, Touched, Tree};
use domain::rules::consequences::{Consequences, Joined, Seat, Written};
use domain::rules::reach::Reach;
use domain::rules::roadmap_death::RoadmapDeath;
use sync_core::id::{RecordId, RecordKey, ScopePlace};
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

    // The account records the intent's own deltas wrote, as the domain reads writes.
    pub fn account_writes(&self, intent: &IntentView<'_>) -> Result<AccountWrites, CodecError> {
        let mut account = AccountWrites::default();
        for delta in intent.deltas() {
            let roadmap_type = self.codec.roadmap_type(delta.type_decl());
            if roadmap_type == RoadmapType::Tree {
                let address = self.codec.address(intent.scope(), roadmap_type, delta.id());
                account.add_tree(self.codec.tree_write(&address, delta)?);
            }
        }
        Ok(account)
    }

    // The roadmap records the intent's own deltas wrote, as the domain reads writes.
    pub fn roadmap_writes(&self, intent: &IntentView<'_>) -> Result<RoadmapWrites, CodecError> {
        let mut roadmap = RoadmapWrites::default();
        for delta in intent.deltas() {
            let roadmap_type = self.codec.roadmap_type(delta.type_decl());
            let address = self.codec.address(intent.scope(), roadmap_type, delta.id());
            match roadmap_type {
                RoadmapType::Meta => roadmap.add_meta(self.codec.meta_write(&address, delta)?),
                RoadmapType::Node => roadmap.add_step(self.codec.step_write(&address, delta)?),
                RoadmapType::Kind => roadmap.add_kind(self.codec.kind_write(&address, delta)?),
                RoadmapType::Tree
                | RoadmapType::Folder
                | RoadmapType::Edge
                | RoadmapType::Progress
                | RoadmapType::Pointer
                | RoadmapType::Subtask
                | RoadmapType::StepLink
                | RoadmapType::StepNote
                | RoadmapType::CoachThread
                | RoadmapType::CoachMessage
                | RoadmapType::CoachProposal
                | RoadmapType::CoachWriteFate => {}
            }
        }
        Ok(roadmap)
    }

    // The places of the steps whose life a tree intent writes or restores, where its subtrees' reach settles from.
    pub fn living_places(
        &self,
        intent: &IntentView<'_>,
        tree: TreeId,
    ) -> Result<Vec<Parent>, CodecError> {
        let restored = self.codec.restored_steps(intent)?;
        let living = self.roadmap_writes(intent)?.living_steps(&restored);
        Ok(living.into_iter().map(|step| Parent::new(tree, step)).collect())
    }

    // What the intent's own deltas wrote, as the domain reads writes, and the records it joined that a rule reads, in
    // the order it joined them.
    pub fn written(
        &self,
        intent: &IntentView<'_>,
        joined: &[Change],
        seat: &Seat,
    ) -> Result<Written, CodecError> {
        let mut messages: BTreeMap<MessageId, Vec<MessageRegister>> = BTreeMap::new();
        for delta in intent.deltas() {
            let roadmap_type = self.codec.roadmap_type(delta.type_decl());
            if roadmap_type == RoadmapType::CoachMessage {
                let address = self.codec.address(intent.scope(), roadmap_type, delta.id());
                let message = self.codec.minted(&address, MessageId::new)?;
                let registers = self.codec.message_registers(delta);
                messages.entry(message).or_default().extend(registers);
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
            Seat::Account => Writes::default().with_account(self.account_writes(intent)?),
            Seat::Roadmap(tree) => Writes::new(
                *tree,
                self.roadmap_writes(intent)?,
                OverlayWrites::default(),
            ),
            Seat::Overlay { .. } => Writes::default(),
        };
        Ok(Written::new(writes, order, messages))
    }

    // What the check decides once it holds every row it read: the domain's consequences of the intent, encoded.
    pub fn settle(
        &self,
        intent: &IntentView<'_>,
        joined: &[Change],
        seat: &Seat,
        rows: &HeldRows,
    ) -> Result<Effects<ServerDelta>, RuleError> {
        let owner = intent.caller();
        let writer = DomainAccount::new(owner.as_str());
        let origin = match intent.origin() {
            Origin::Replica { .. } => DomainOrigin::Replica,
            Origin::Server { .. } => DomainOrigin::Server,
        };

        let stored = rows.stored(&self.codec)?;
        let after = rows.joined(&self.codec)?;
        let written = self.written(intent, joined, seat)?;

        let settled = Consequences::new(origin, &writer, seat, &stored, after, &written).settle();
        let changes =
            settled.map_err(|refusal| RuleError::Refused(self.refusals.refusal(&refusal)))?;
        Ok(self.codec.encode(&changes, &self.codec.account_scope(owner), rows.stamps()))
    }

    // Each scope's meta, and the step each of these trees hangs from where its holder is among them.
    pub async fn find_reached<T, L: Locked<T>>(
        &self,
        branches: &Branches,
        reached: &BTreeSet<TreeId>,
        rows: HeldRows,
        locked: &mut L,
    ) -> Result<HeldRows, RuleError> {
        let meta = self.codec.meta_id();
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
                let republished = self.codec.writes_visibility(intent).then_some(tree);
                let places = self.living_places(intent, tree)?;
                if republished.is_none() && places.is_empty() {
                    return Ok(Declared::default());
                }

                let trees = self.discovery.find_trees(locked.storage(), owner).await?;
                let branches = Branches::new(trees.iter().collect());
                let reached = Reach::read_trees(&branches, republished, &places);
                let others = reached.into_iter().filter(|&reached| reached != tree);
                let trees = others.map(|tree| self.codec.tree_scope(tree));
                Ok(Declared::new(trees.chain([account]).collect()))
            }
            ScopePlace::Product { .. } => {
                let dying = self.account_writes(intent)?.dying_trees();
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
        let meta = self.codec.meta_id();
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

                let mut joined_trees = Vec::new();
                for change in
                    joined.iter().filter(|change| joined_type(change) == RoadmapType::Tree)
                {
                    let after = change.after();
                    let address = self.codec.address(change.scope(), RoadmapType::Tree, after.id());
                    joined_trees.push(self.codec.tree(&address, after.record())?);
                }
                let dying = RoadmapDeath::dying(&self.account_writes(intent)?, &joined_trees);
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

        let mut touched_steps = Vec::new();
        for change in joined.iter().filter(|change| joined_type(change) == RoadmapType::Node) {
            let after = change.after();
            let address = self.codec.address(change.scope(), RoadmapType::Node, after.id());
            let before = change.before().map(|row| self.codec.step(&address, row.record()));
            let touched = Touched::new(
                before.transpose()?,
                Some(self.codec.step(&address, after.record())?),
            );
            touched_steps.push((self.codec.held_tree(change.scope()), touched));
        }
        let mut places = Reach::flipped_steps(&touched_steps);

        let mut republished = None;
        if let Seat::Roadmap(tree) = seat {
            places.extend(self.living_places(intent, tree)?);
            republished = self.codec.writes_visibility(intent).then_some(tree);
        }
        if republished.is_some() || !places.is_empty() {
            let tree_rows = self.discovery.find_tree_rows(locked.storage(), owner).await?;
            let trees = self.discovery.find_trees(locked.storage(), owner).await?;
            let branches = Branches::new(trees.iter().collect());
            rows = rows.with_stored(&account, tree_rows);

            let reached = Reach::read_trees(&branches, republished, &places);
            rows = self.find_reached(&branches, &reached, rows, locked).await?;
        }

        let rows = rows.with_changes(joined);
        self.settle(intent, joined, &seat, &rows)
    }
}

#[cfg(test)]
mod tests {
    use sync_core::clock::EpochMs;
    use sync_core::delta::Delta;
    use sync_core::id::{AccountId, ReplicaId, ScopeKey};
    use sync_core::jcs::Canonical;
    use sync_core::json::Json;
    use sync_core::row::Row;
    use sync_core::seq::IntentNumber;
    use sync_core::versions::Slot;
    use sync_server::ports::product::IntentDelta;
    use sync_server::ports::store::Epoch;
    use sync_server::refusal::{ProductCode, Refusal, RefusalCode};

    use super::*;
    use crate::binding::RoadmapBinding;
    use crate::discovery::StoredOwnerReads;

    fn rules(binding: &RoadmapBinding) -> RoadmapRules<StoredOwnerReads> {
        let codec = Arc::new(RecordCodec::new(binding.registry()).unwrap());
        let discovery = Arc::new(Discovery::new(Arc::clone(&codec), StoredOwnerReads));
        let refusals = Arc::new(WireRefusals::new(binding.registry()).unwrap());
        RoadmapRules::new(codec, discovery, refusals)
    }

    fn row(binding: &RoadmapBinding, row: &str) -> Row {
        Row::decode(binding.registry(), &Json::parse(row.as_bytes()).unwrap()).unwrap()
    }

    fn delta(binding: &RoadmapBinding, delta: &str) -> IntentDelta {
        let delta = Json::parse(delta.as_bytes()).unwrap();
        let type_name = delta.get("t").and_then(Json::as_str).unwrap();
        let type_decl = binding.registry().type_decl(type_name).unwrap();
        IntentDelta::Replica {
            id: RecordId::new(delta.get("id").unwrap()).unwrap(),
            delta: Delta::decode(type_decl, &delta).unwrap(),
        }
    }

    fn settled(
        rules: &RoadmapRules<StoredOwnerReads>,
        scope: &ScopeKey,
        deltas: &[IntentDelta],
        joined: &[Change],
        seat: &Seat,
        rows: HeldRows,
    ) -> Result<Vec<String>, RuleError> {
        let caller = AccountId::new("A").unwrap();
        let origin = Origin::Replica {
            replica: ReplicaId::new("rp_00000000000000000000000000000001").unwrap(),
            n: IntentNumber::new(1).unwrap(),
        };
        let epoch = Epoch::new("ep-1");
        let now = EpochMs::new(3000).unwrap();
        let intent = IntentView::new(scope, &caller, &origin, now, &epoch, deltas, &[]);

        let rows = rows.with_changes(joined);
        let effects = rules.settle(&intent, joined, seat, &rows)?;
        let deltas = effects.deltas().iter().flat_map(|(scope, deltas)| {
            deltas.iter().map(move |delta| {
                let delta = Canonical::new(&delta.to_json());
                format!("{} {}", scope.as_str(), delta.as_str())
            })
        });
        Ok(deltas.collect())
    }

    fn conversations(binding: &RoadmapBinding) -> Vec<Row> {
        [
            r#"{"t":"coachThread","id":"thread0001","life":["alive","1000:0:r_aaaaaaaaaaaa"],"born":"1000:0:r_aaaaaaaaaaaa",
                "f":{"title":["Plan my week","1000:0:r_aaaaaaaaaaaa"],"treeId":["t_0000000000000001","1000:0:r_aaaaaaaaaaaa"]},"seq":1,"rc":1,"ru":1}"#,
            r#"{"t":"coachMessage","id":"message0001","life":["alive","1000:0:r_aaaaaaaaaaaa"],"born":"1000:0:r_aaaaaaaaaaaa",
                "f":{"threadId":["thread0001","1000:0:r_aaaaaaaaaaaa"],"role":["person","1000:0:r_aaaaaaaaaaaa"],
                "text":["Plan my week","1000:0:r_aaaaaaaaaaaa"]},"seq":1,"rc":1,"ru":1}"#,
            r#"{"t":"coachMessage","id":"message0002","life":["alive","1100:0:r_aaaaaaaaaaaa"],"born":"1100:0:r_aaaaaaaaaaaa",
                "f":{"threadId":["thread0001","1100:0:r_aaaaaaaaaaaa"],"role":["coach","1100:0:r_aaaaaaaaaaaa"],
                "state":["completed","1200:0:r_aaaaaaaaaaaa"],"text":["Done","1200:0:r_aaaaaaaaaaaa"]},"seq":1,"rc":1,"ru":1}"#,
            r#"{"t":"coachProposal","id":"proposal001","life":["alive","1200:0:r_aaaaaaaaaaaa"],"born":"1200:0:r_aaaaaaaaaaaa",
                "f":{"messageId":["message0002","1200:0:r_aaaaaaaaaaaa"],"threadId":["thread0001","1200:0:r_aaaaaaaaaaaa"],
                "treeId":["t_0000000000000001","1200:0:r_aaaaaaaaaaaa"]},"seq":1,"rc":1,"ru":1}"#,
            r#"{"t":"coachWriteFate","id":"fate000001","life":["alive","1300:0:r_aaaaaaaaaaaa"],"born":"1300:0:r_aaaaaaaaaaaa",
                "f":{"messageId":["message0002","1300:0:r_aaaaaaaaaaaa"],"receipt":[0,"1300:0:r_aaaaaaaaaaaa"],
                "fate":["undone","1300:0:r_aaaaaaaaaaaa"]},"seq":1,"rc":1,"ru":1}"#,
            r#"{"t":"coachThread","id":"thread0002","life":["alive","1400:0:r_aaaaaaaaaaaa"],"born":"1400:0:r_aaaaaaaaaaaa",
                "f":{"title":["All roadmaps","1400:0:r_aaaaaaaaaaaa"],"treeId":[null,"1400:0:r_aaaaaaaaaaaa"]},"seq":1,"rc":1,"ru":1}"#,
            r#"{"t":"coachMessage","id":"message0003","life":["alive","1400:0:r_aaaaaaaaaaaa"],"born":"1400:0:r_aaaaaaaaaaaa",
                "f":{"threadId":["thread0002","1400:0:r_aaaaaaaaaaaa"],"role":["person","1400:0:r_aaaaaaaaaaaa"],
                "text":["Big task","1400:0:r_aaaaaaaaaaaa"]},"seq":1,"rc":1,"ru":1}"#,
        ]
        .map(|stored| row(binding, stored))
        .into()
    }

    #[test]
    fn a_conversation_s_death_kills_its_messages_their_write_fates_and_its_proposals_and_no_other_conversation()
     {
        let binding = RoadmapBinding::new().unwrap();
        let rules = rules(&binding);
        let account = rules.codec.account_scope(&AccountId::new("A").unwrap());
        let stored = conversations(&binding);
        let ended = row(
            &binding,
            r#"{"t":"coachThread","id":"thread0001","life":["dead","3000:0:r_aaaaaaaaaaaa"],"born":"1000:0:r_aaaaaaaaaaaa",
                "f":{"title":["Plan my week","1000:0:r_aaaaaaaaaaaa"],"treeId":["t_0000000000000001","1000:0:r_aaaaaaaaaaaa"]},"seq":2,"rc":1,"ru":2}"#,
        );
        let deltas = [delta(
            &binding,
            r#"{"t":"coachThread","id":"thread0001","life":["dead","3000:0:r_aaaaaaaaaaaa"]}"#,
        )];
        let joined = [Change::new(
            account.clone(),
            Some(stored[0].clone()),
            ended,
            BTreeSet::new(),
        )];

        let rows = HeldRows::new().with_stored(&account, stored);
        let effects = settled(&rules, &account, &deltas, &joined, &Seat::Account, rows);

        assert_eq!(
            effects.unwrap(),
            [
                r#"acct:A/roadmap {"born":"1000:0:r_aaaaaaaaaaaa","id":"message0001","life":["dead",null],"t":"coachMessage"}"#,
                r#"acct:A/roadmap {"born":"1100:0:r_aaaaaaaaaaaa","id":"message0002","life":["dead",null],"t":"coachMessage"}"#,
                r#"acct:A/roadmap {"born":"1200:0:r_aaaaaaaaaaaa","id":"proposal001","life":["dead",null],"t":"coachProposal"}"#,
                r#"acct:A/roadmap {"born":"1300:0:r_aaaaaaaaaaaa","id":"fate000001","life":["dead",null],"t":"coachWriteFate"}"#,
            ]
        );
    }

    #[test]
    fn a_message_s_text_written_once_its_turn_ended_is_refused_as_turn_final() {
        let binding = RoadmapBinding::new().unwrap();
        let rules = rules(&binding);
        let account = rules.codec.account_scope(&AccountId::new("A").unwrap());
        let stored = conversations(&binding);
        let rewritten = row(
            &binding,
            r#"{"t":"coachMessage","id":"message0002","life":["alive","1100:0:r_aaaaaaaaaaaa"],"born":"1100:0:r_aaaaaaaaaaaa",
                "f":{"threadId":["thread0001","1100:0:r_aaaaaaaaaaaa"],"role":["coach","1100:0:r_aaaaaaaaaaaa"],
                "state":["completed","1200:0:r_aaaaaaaaaaaa"],"text":["Changed","3000:0:r_aaaaaaaaaaaa"]},"seq":2,"rc":1,"ru":2}"#,
        );
        let deltas = [delta(
            &binding,
            r#"{"t":"coachMessage","id":"message0002","born":"1100:0:r_aaaaaaaaaaaa","f":{"text":["Changed","3000:0:r_aaaaaaaaaaaa"]}}"#,
        )];
        let joined = [Change::new(
            account.clone(),
            Some(stored[2].clone()),
            rewritten,
            BTreeSet::new(),
        )];

        let rows = HeldRows::new().with_stored(&account, stored);
        let effects = settled(&rules, &account, &deltas, &joined, &Seat::Account, rows);

        let turn_final = ProductCode::new(binding.registry(), "turn-final").unwrap();
        assert_eq!(
            effects,
            Err(RuleError::Refused(Refusal::new(RefusalCode::Product(
                turn_final
            ))))
        );
    }

    #[test]
    fn a_tree_intent_settles_from_each_step_whose_life_it_writes_or_whose_life_it_restores() {
        let binding = RoadmapBinding::new().unwrap();
        let rules = rules(&binding);
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let scope = rules.codec.tree_scope(tree);
        let deltas = [
            delta(
                &binding,
                r#"{"t":"node","id":"basics","life":["dead","3000:0:r_aaaaaaaaaaaa"]}"#,
            ),
            delta(
                &binding,
                r#"{"t":"node","id":"relabelled","f":{"label":["Big task","3000:0:r_aaaaaaaaaaaa"]}}"#,
            ),
        ];
        let node = rules.codec.type_decl(RoadmapType::Node).id();
        let restorable = [
            (
                RecordKey::new(node, RecordId::named("restored")),
                Slot::Life,
            ),
            (
                RecordKey::new(node, RecordId::named("renamed")),
                Slot::Field(Box::from("label")),
            ),
        ];
        let caller = AccountId::new("A").unwrap();
        let origin = Origin::Server { request: None };
        let epoch = Epoch::new("ep-1");
        let now = EpochMs::new(3000).unwrap();
        let intent = IntentView::new(&scope, &caller, &origin, now, &epoch, &deltas, &[])
            .with_restorable_slots(&restorable);

        let places = rules.living_places(&intent, tree).unwrap();

        let steps: Vec<&str> = places.iter().map(|place| place.step().as_str()).collect();
        assert_eq!(steps, ["basics", "restored"]);
    }

    #[test]
    fn a_published_roadmap_opens_its_own_reach_and_that_of_the_subtree_hanging_from_its_step() {
        let binding = RoadmapBinding::new().unwrap();
        let rules = rules(&binding);
        let account = rules.codec.account_scope(&AccountId::new("A").unwrap());
        let root = rules.codec.tree_scope(TreeId::new("t_0000000000000001").unwrap());
        let subtree = rules.codec.tree_scope(TreeId::new("t_0000000000000002").unwrap());
        let trees = [
            r#"{"t":"tree","id":"t_0000000000000001","life":["alive","1000:0:r_aaaaaaaaaaaa"],"born":"1000:0:r_aaaaaaaaaaaa","seq":1,"rc":1,"ru":1}"#,
            r#"{"t":"tree","id":"t_0000000000000002","life":["alive","2000:0:srv"],"born":"2000:0:srv",
                "f":{"parent":[{"tree":"t_0000000000000001","step":"basics"},"2000:0:srv"]},"seq":2,"rc":2,"ru":2}"#,
        ]
        .map(|stored| row(&binding, stored));
        let private_root = row(
            &binding,
            r#"{"t":"meta","id":"meta","f":{"title":["Big task","1000:0:r_aaaaaaaaaaaa"]},"seq":1,"rc":1,"ru":1}"#,
        );
        let public_root = row(
            &binding,
            r#"{"t":"meta","id":"meta","f":{"title":["Big task","1000:0:r_aaaaaaaaaaaa"],"visibility":["public","3000:0:r_aaaaaaaaaaaa"]},
                "seq":2,"rc":1,"ru":2}"#,
        );
        let basics = row(
            &binding,
            r#"{"t":"node","id":"basics","life":["alive","1000:0:r_aaaaaaaaaaaa"],"born":"1000:0:r_aaaaaaaaaaaa","seq":1,"rc":1,"ru":1}"#,
        );
        let subtree_meta = row(
            &binding,
            r#"{"t":"meta","id":"meta","f":{"root":["t_0000000000000001","2000:0:srv"],
                "parent":[{"tree":"t_0000000000000001","step":"basics"},"2000:0:srv"],"depth":[1,"2000:0:srv"]},"seq":1,"rc":2,"ru":2}"#,
        );
        let deltas = [delta(
            &binding,
            r#"{"t":"meta","id":"meta","f":{"visibility":["public","3000:0:r_aaaaaaaaaaaa"]}}"#,
        )];
        let joined = [Change::new(
            root.clone(),
            Some(private_root.clone()),
            public_root,
            BTreeSet::new(),
        )];

        let rows = HeldRows::new()
            .with_stored(&account, trees.into())
            .with_stored(&root, vec![private_root, basics])
            .with_stored(&subtree, vec![subtree_meta]);
        let seat = Seat::Roadmap(TreeId::new("t_0000000000000001").unwrap());
        let effects = settled(&rules, &root, &deltas, &joined, &seat, rows);

        assert_eq!(
            effects.unwrap(),
            [
                r#"tree:t_0000000000000001 {"f":{"reach":["public",null]},"id":"meta","t":"meta"}"#,
                r#"tree:t_0000000000000002 {"f":{"reach":["public",null]},"id":"meta","t":"meta"}"#,
            ]
        );
    }
}

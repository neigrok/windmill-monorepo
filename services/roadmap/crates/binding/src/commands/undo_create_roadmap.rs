use std::slice;
use std::sync::Arc;

use domain::branches::Branches;
use domain::commands::inverses::Undone;
use domain::commands::undo_create_roadmap::CreatedRoadmap;
use domain::ids::{TreeId, TreeSeq};
use sync_core::id::RecordId;
use sync_core::json::Json;
use sync_server::errors::RuleError;
use sync_server::ports::inverse::{InverseCall, SkipCode, Undo};
use sync_server::ports::product::{Declared, Locked};
use sync_server::refusal::{Refusal, RefusalCode};

use crate::codec::{RecordCodec, RoadmapType};
use crate::discovery::{Discovery, OwnerReads};
use crate::errors::WireRefusals;
use crate::held::HeldRows;

// `roadmap.undoCreateRoadmap`: loads what the domain's Undo reads, and writes what it answers.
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

    pub fn created(&self, args: &Json) -> Result<CreatedRoadmap, Refusal> {
        let tree = args.get("input").and_then(|input| input.get("tree")?.as_str());
        let tree = tree.and_then(|tree| TreeId::new(tree).ok());
        let tree = tree.ok_or_else(|| Refusal::new(RefusalCode::Invalid))?;
        Ok(CreatedRoadmap::new(tree))
    }

    pub async fn declare<T, L: Locked<T>>(
        &self,
        call: &InverseCall<'_>,
        locked: &mut L,
    ) -> Result<Declared, RuleError>
    where
        O: OwnerReads<T>,
    {
        let created = self.created(call.args())?;
        let owner = call.intent().caller();
        let trees = self.discovery.find_trees(locked.storage(), owner).await?;

        let dying = [created.tree()];
        let openers = self.discovery.find_openers(locked.storage(), owner, &trees, &dying, None);
        let openers = openers.await?;
        Ok(Declared::new(
            self.discovery.opener_scopes(owner, &trees, &openers),
        ))
    }

    pub fn proves(&self, call: &InverseCall<'_>) -> bool {
        let Ok(created) = self.created(call.args()) else {
            return false;
        };

        let account = self.codec.account_scope(call.intent().caller());
        self.codec.proves(call.evidence(), &account, &created.proof())
    }

    pub async fn undo<T, L: Locked<T>>(
        &self,
        call: &InverseCall<'_>,
        locked: &mut L,
    ) -> Result<Undo, RuleError>
    where
        O: OwnerReads<T>,
    {
        let created = self.created(call.args())?;
        let owner = call.intent().caller();

        let own = locked.own_scope();
        let tree = RecordId::named(&created.tree().text());
        let tree_type = self.codec.type_decl(RoadmapType::Tree).id();
        let stored = locked.find_stored(&own, tree_type, slice::from_ref(&tree)).await?;
        let rows = HeldRows::new().with_found(own.key(), stored);

        let overlay = locked.declared(&self.codec.overlay_scope(owner, created.tree()))?;
        let written = locked.head(&overlay).map_or(0, |head| head.seq().get());

        let trees = self.discovery.find_trees(locked.storage(), owner).await?;
        let dying = [created.tree()];
        let openers = self.discovery.find_openers(locked.storage(), owner, &trees, &dying, None);
        let openers = openers.await?;

        let held = rows.stored(&self.codec)?;
        let branches = Branches::new(trees.iter().collect());
        let undone = created
            .undo(
                &branches,
                held.tree(created.tree()),
                TreeSeq::new(written),
                &openers,
            )
            .map_err(|refusal| self.refusals.command_refusal(&refusal))?;

        match undone {
            Undone::Applied(changes) => Ok(Undo::Applied {
                effects: self.codec.command_effects(&changes, own.key(), rows.stamps()),
                write: Vec::new(),
            }),
            Undone::ScopeChanged => Ok(Undo::Skipped(SkipCode::ScopeChanged)),
        }
    }
}

#[cfg(test)]
mod tests {
    use sync_core::clock::EpochMs;
    use sync_core::id::{AccountId, ReplicaId};
    use sync_core::seq::IntentNumber;
    use sync_server::ports::inverse::Evidence;
    use sync_server::ports::product::{IntentView, Origin};
    use sync_server::ports::store::Epoch;

    use super::*;
    use crate::binding::RoadmapBinding;
    use crate::discovery::StoredOwnerReads;

    #[test]
    fn the_undo_is_proven_by_evidence_that_its_roadmap_s_record_and_scope_are_unchanged_since_it_was_created()
     {
        let binding = RoadmapBinding::new().unwrap();
        let codec = Arc::new(RecordCodec::new(binding.registry()).unwrap());
        let discovery = Arc::new(Discovery::new(Arc::clone(&codec), StoredOwnerReads));
        let refusals = Arc::new(WireRefusals::new(binding.registry()).unwrap());
        let inverse = UndoCreateRoadmap::new(Arc::clone(&codec), discovery, refusals);

        let caller = AccountId::new("A").unwrap();
        let scope = codec.account_scope(&caller);
        let origin = Origin::Replica {
            replica: ReplicaId::new("rp_00000000000000000000000000000001").unwrap(),
            n: IntentNumber::new(1).unwrap(),
        };
        let epoch = Epoch::new("ep-1");
        let now = EpochMs::new(3000).unwrap();
        let intent = IntentView::new(&scope, &caller, &origin, now, &epoch, &[], &[]);
        let command = binding.registry().command_id("roadmap.undoCreateRoadmap").unwrap();
        let args = Json::parse(br#"{"input":{"tree":"t_0000000000000001"}}"#).unwrap();
        let evidence = |evidence: &str| {
            let evidence = Json::parse(evidence.as_bytes()).unwrap();
            Evidence::parse(binding.registry(), &caller, &evidence).unwrap()
        };
        let unchanged = evidence(
            r#"{"expectedEpoch":"ep-1",
                "ownedFields":[],
                "unchangedCreatedRecords":[{"record":{"scope":"self/roadmap","t":"tree","id":"t_0000000000000001"},"rowSeq":1,"footprint":[{"slot":{"kind":"born"},"version":{"kind":"stamp","stamp":"2000:0:srv"}},{"slot":{"kind":"life"},"version":{"kind":"stamp","stamp":"2000:0:srv"}}]}],
                "unchangedCreatedScopes":[{"scope":"tree/t_0000000000000001","seq":1}]}"#,
        );
        let scope_unproven = evidence(
            r#"{"expectedEpoch":"ep-1",
                "ownedFields":[],
                "unchangedCreatedRecords":[{"record":{"scope":"self/roadmap","t":"tree","id":"t_0000000000000001"},"rowSeq":1,"footprint":[{"slot":{"kind":"born"},"version":{"kind":"stamp","stamp":"2000:0:srv"}},{"slot":{"kind":"life"},"version":{"kind":"stamp","stamp":"2000:0:srv"}}]}],
                "unchangedCreatedScopes":[]}"#,
        );
        let elsewhere = evidence(
            r#"{"expectedEpoch":"ep-1",
                "ownedFields":[],
                "unchangedCreatedRecords":[{"record":{"scope":"self/roadmap","t":"tree","id":"t_0000000000000002"},"rowSeq":1,"footprint":[{"slot":{"kind":"born"},"version":{"kind":"stamp","stamp":"2000:0:srv"}},{"slot":{"kind":"life"},"version":{"kind":"stamp","stamp":"2000:0:srv"}}]}],
                "unchangedCreatedScopes":[{"scope":"tree/t_0000000000000002","seq":1}]}"#,
        );

        let proves = |evidence: &Evidence| {
            inverse.proves(&InverseCall::new(intent, command, &args, evidence))
        };

        assert_eq!(
            [
                proves(&unchanged),
                proves(&scope_unproven),
                proves(&elsewhere)
            ],
            [true, false, false]
        );
    }
}

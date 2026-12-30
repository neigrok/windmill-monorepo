use std::sync::Arc;

use product_roadmap::commands::inverses::Undone;
use product_roadmap::commands::undo_create_roadmap::CreatedRoadmap;
use product_roadmap::ids::{TreeId, TreeSeq};
use product_roadmap::rules::roadmap_death::RoadmapDeath;
use sync_core::codes::RefusalCode;
use sync_core::json::Json;
use sync_server::errors::RuleError;
use sync_server::ports::inverse::{InverseCall, SkipCode, Undo};
use sync_server::ports::product::{Declared, Discovery, Locked};
use sync_server::refusal::Refusal;

use crate::codec::{RecordCodec, RoadmapType};
use crate::errors::WireRefusals;
use crate::held::HeldRows;
use crate::reached::ReachedScopes;

// `roadmap.undoCreateRoadmap`: loads what the domain's Undo reads, and writes what it answers.
pub struct UndoCreateRoadmap {
    codec: Arc<RecordCodec>,
    reached: Arc<ReachedScopes>,
    refusals: Arc<WireRefusals>,
}

impl UndoCreateRoadmap {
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

    pub fn created(&self, args: &Json) -> Result<CreatedRoadmap, Refusal> {
        let tree = args.get("input").and_then(|input| input.get("tree")?.as_str());
        let tree = tree.and_then(|tree| TreeId::new(tree).ok());
        let tree = tree.ok_or_else(|| Refusal::new(RefusalCode::Invalid))?;
        Ok(CreatedRoadmap::new(tree))
    }

    // The roadmap's death: the overlays where his pointers open it or a subtree under it, their trees and branches.
    pub async fn declare<T, D: Discovery<T>>(
        &self,
        call: &InverseCall<'_>,
        discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        let created = self.created(call.args())?;
        let owner = call.intent().caller();

        let trees = self.reached.find_trees(discovery).await?;
        let dying = [created.tree()];
        let scopes = self.reached.find_opener_scopes(discovery, owner, &trees, &dying, None);
        Ok(Declared::new(scopes.await?))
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
    ) -> Result<Undo, RuleError> {
        let created = self.created(call.args())?;
        let owner = call.intent().caller();

        let own = locked.own_scope();
        let tree_type = self.codec.type_decl(RoadmapType::Tree);
        let rows = HeldRows::new().with_stored(own.key(), locked.find_rows(&own, tree_type).await?);

        let overlay = locked.declared(&self.codec.overlay_scope(owner, created.tree()))?;
        let written = locked.head(&overlay).map_or(0, |head| head.seq().get());

        let branches = rows.stored(&self.codec)?.branches();
        let lost = RoadmapDeath::new(&branches, Vec::new()).lost(&[created.tree()]);
        let rows = self.reached.find_opener_rows(locked, owner, &branches, &lost, rows).await?;

        let held = rows.stored(&self.codec)?;
        let death = RoadmapDeath::new(&branches, held.roadmaps().iter().collect());
        let openers = death.openers(&lost, None);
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

    #[test]
    fn the_undo_is_proven_by_evidence_that_its_roadmap_s_record_and_scope_are_unchanged_since_it_was_created()
     {
        let binding = RoadmapBinding::new().unwrap();
        let codec = Arc::new(RecordCodec::new(Arc::clone(binding.registry())).unwrap());
        let reached = Arc::new(ReachedScopes::new(Arc::clone(&codec)));
        let refusals = Arc::new(WireRefusals::new(binding.registry()).unwrap());
        let inverse = UndoCreateRoadmap::new(Arc::clone(&codec), reached, refusals);

        let caller = AccountId::new("A").unwrap();
        let scope = codec.account_scope(&caller);
        let origin = Origin::Replica {
            replica: ReplicaId::new("rp_00000000000000000000000000000001").unwrap(),
            n: IntentNumber::new(1).unwrap(),
        };
        let epoch = Epoch::new("ep-1").unwrap();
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

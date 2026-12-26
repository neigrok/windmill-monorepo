use std::collections::BTreeSet;
use std::slice;
use std::sync::Arc;

use product_roadmap::commands::inverses::Undone;
use product_roadmap::commands::undo_create_subtree::PlantedSubtree;
use product_roadmap::ids::{StepId, TreeId, TreeSeq};
use product_roadmap::records::Life;
use product_roadmap::rules::roadmap_death::RoadmapDeath;
use sync_core::codes::RefusalCode;
use sync_core::id::RecordId;
use sync_core::json::Json;
use sync_server::errors::RuleError;
use sync_server::ports::inverse::{InverseCall, SkipCode, Undo};
use sync_server::ports::product::{Declared, Discovery, Locked};
use sync_server::refusal::Refusal;

use crate::codec::{RecordCodec, RoadmapType};
use crate::errors::WireRefusals;
use crate::held::HeldRows;
use crate::reached::ReachedScopes;

// `roadmap.undoCreateSubtree`: loads what the domain's Undo reads, and writes what it answers.
pub struct UndoCreateSubtree {
    codec: Arc<RecordCodec>,
    reached: Arc<ReachedScopes>,
    refusals: Arc<WireRefusals>,
}

impl UndoCreateSubtree {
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

    pub fn planted(&self, args: &Json) -> Result<PlantedSubtree, Refusal> {
        let input = args.get("input");
        let tree = |name: &str| input?.get(name)?.as_str().and_then(|id| TreeId::new(id).ok());
        let step = input.and_then(|input| input.get("step")?.as_str());
        let step = step.and_then(|id| StepId::new(id).ok());
        let (Some(tree), Some(step), Some(subtree)) = (tree("tree"), step, tree("subtree")) else {
            return Err(Refusal::new(RefusalCode::Invalid));
        };

        Ok(PlantedSubtree::new(tree, step, subtree))
    }

    // The holder and the subtree where they stand, and the overlays, trees and branches of the subtree's death.
    pub async fn declare<T, D: Discovery<T>>(
        &self,
        call: &InverseCall<'_>,
        discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        let planted = self.planted(call.args())?;
        let owner = call.intent().caller();

        let trees = self.reached.find_trees(discovery).await?;
        let dying = [planted.subtree()];
        let uprooted = planted.place();
        let scopes = self
            .reached
            .find_opener_scopes(discovery, owner, &trees, &dying, Some(&uprooted))
            .await?;

        let planted_trees = BTreeSet::from([
            self.codec.scope_tree(planted.tree()),
            self.codec.scope_tree(planted.subtree()),
        ]);
        Ok(Declared::new(scopes).with_standing_trees(planted_trees))
    }

    pub fn proves(&self, call: &InverseCall<'_>) -> bool {
        let Ok(planted) = self.planted(call.args()) else {
            return false;
        };

        let account = self.codec.account_scope(call.intent().caller());
        self.codec.proves(call.evidence(), &account, &planted.proof())
    }

    pub async fn undo<T, L: Locked<T>>(
        &self,
        call: &InverseCall<'_>,
        locked: &mut L,
    ) -> Result<Undo, RuleError> {
        let planted = self.planted(call.args())?;
        let owner = call.intent().caller();

        let own = locked.own_scope();
        let tree_type = self.codec.type_decl(RoadmapType::Tree);
        let rows = HeldRows::new().with_stored(own.key(), locked.find_rows(&own, tree_type).await?);

        let overlay = locked.declared(&self.codec.overlay_scope(owner, planted.subtree()))?;
        let written = locked.head(&overlay).map_or(0, |head| head.seq().get());

        let branches = rows.stored(&self.codec)?.branches();
        let lost = RoadmapDeath::new(&branches, Vec::new()).lost(&[planted.subtree()]);
        let mut rows = self.reached.find_opener_rows(locked, owner, &branches, &lost, rows).await?;

        if branches.tree(planted.tree()).is_some_and(Life::present) {
            let holder = locked.declared(&self.codec.tree_scope(planted.tree()))?;
            let step = RecordId::named(planted.step().as_str());
            let node_type = self.codec.type_decl(RoadmapType::Node);
            let steps = locked.find_stored(&holder, node_type, slice::from_ref(&step)).await?;
            rows = rows.with_found(holder.key(), steps);
        }

        let held = rows.stored(&self.codec)?;
        let place = planted.place();
        let death = RoadmapDeath::new(&branches, held.roadmaps().iter().collect());
        let openers = death.openers(&lost, Some(&place));
        let undone = planted
            .undo(
                held.tree(planted.subtree()),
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
    fn the_undo_is_proven_by_evidence_that_the_step_s_branch_and_the_subtree_s_record_and_scope_are_unchanged()
     {
        let binding = RoadmapBinding::new().unwrap();
        let codec = Arc::new(RecordCodec::new(Arc::clone(binding.registry())).unwrap());
        let reached = Arc::new(ReachedScopes::new(Arc::clone(&codec)));
        let refusals = Arc::new(WireRefusals::new(binding.registry()).unwrap());
        let inverse = UndoCreateSubtree::new(Arc::clone(&codec), reached, refusals);

        let caller = AccountId::new("A").unwrap();
        let scope = codec.account_scope(&caller);
        let origin = Origin::Replica {
            replica: ReplicaId::new("rp_00000000000000000000000000000001").unwrap(),
            n: IntentNumber::new(1).unwrap(),
        };
        let epoch = Epoch::new("ep-1").unwrap();
        let now = EpochMs::new(3000).unwrap();
        let intent = IntentView::new(&scope, &caller, &origin, now, &epoch, &[], &[]);
        let command = binding.registry().command_id("roadmap.undoCreateSubtree").unwrap();
        let args = Json::parse(br#"{"input":{"tree":"t_0000000000000001","step":"basics","subtree":"t_0000000000000002"}}"#).unwrap();
        let evidence = |evidence: &str| {
            let evidence = Json::parse(evidence.as_bytes()).unwrap();
            Evidence::parse(binding.registry(), &caller, &evidence).unwrap()
        };
        let unchanged = evidence(
            r#"{"expectedEpoch":"ep-1",
                "ownedFields":[{"target":{"scope":"tree/t_0000000000000001","t":"node","id":"basics","slot":{"kind":"field","name":"branch"}},"version":{"kind":"stamp","stamp":"2000:0:srv"}}],
                "unchangedCreatedRecords":[{"record":{"scope":"self/roadmap","t":"tree","id":"t_0000000000000002"},"rowSeq":1,"footprint":[{"slot":{"kind":"born"},"version":{"kind":"stamp","stamp":"2000:0:srv"}},{"slot":{"kind":"life"},"version":{"kind":"stamp","stamp":"2000:0:srv"}}]}],
                "unchangedCreatedScopes":[{"scope":"tree/t_0000000000000002","seq":1}]}"#,
        );
        let branch_unproven = evidence(
            r#"{"expectedEpoch":"ep-1",
                "ownedFields":[{"target":{"scope":"tree/t_0000000000000001","t":"node","id":"advanced","slot":{"kind":"field","name":"branch"}},"version":{"kind":"stamp","stamp":"2000:0:srv"}}],
                "unchangedCreatedRecords":[{"record":{"scope":"self/roadmap","t":"tree","id":"t_0000000000000002"},"rowSeq":1,"footprint":[{"slot":{"kind":"born"},"version":{"kind":"stamp","stamp":"2000:0:srv"}},{"slot":{"kind":"life"},"version":{"kind":"stamp","stamp":"2000:0:srv"}}]}],
                "unchangedCreatedScopes":[{"scope":"tree/t_0000000000000002","seq":1}]}"#,
        );
        let record_unproven = evidence(
            r#"{"expectedEpoch":"ep-1",
                "ownedFields":[{"target":{"scope":"tree/t_0000000000000001","t":"node","id":"basics","slot":{"kind":"field","name":"branch"}},"version":{"kind":"stamp","stamp":"2000:0:srv"}}],
                "unchangedCreatedRecords":[],
                "unchangedCreatedScopes":[]}"#,
        );

        let proves = |evidence: &Evidence| {
            inverse.proves(&InverseCall::new(intent, command, &args, evidence))
        };

        assert_eq!(
            [
                proves(&unchanged),
                proves(&branch_unproven),
                proves(&record_unproven)
            ],
            [true, false, false]
        );
    }
}

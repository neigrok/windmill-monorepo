use std::sync::Arc;

use domain::commands::inverses::Undone;
use domain::commands::redo_create_subtree::Replanting;
use domain::roadmap::Roadmap;
use sync_core::json::Json;
use sync_server::errors::RuleError;
use sync_server::ports::inverse::{InverseCall, SkipCode, Undo};
use sync_server::ports::product::{Declared, Discovery, Locked};
use sync_server::refusal::{Refusal, RefusalCode};

use crate::codec::RecordCodec;
use crate::commands::create_subtree::CreateSubtree;
use crate::errors::WireRefusals;
use crate::held::HeldRows;
use crate::reached::ReachedScopes;

// `roadmap.redoCreateSubtree`: loads the holder as `roadmap.createSubtree` does, and plants what the domain answers.
pub struct RedoCreateSubtree {
    codec: Arc<RecordCodec>,
    reached: Arc<ReachedScopes>,
    planter: CreateSubtree,
    refusals: Arc<WireRefusals>,
}

impl RedoCreateSubtree {
    pub fn new(
        codec: Arc<RecordCodec>,
        reached: Arc<ReachedScopes>,
        refusals: Arc<WireRefusals>,
    ) -> Self {
        Self {
            planter: CreateSubtree::new(
                Arc::clone(&codec),
                Arc::clone(&reached),
                Arc::clone(&refusals),
            ),
            codec,
            reached,
            refusals,
        }
    }

    pub fn replanting(&self, args: &Json) -> Result<Replanting, Refusal> {
        let input = args.get("input").ok_or_else(|| Refusal::new(RefusalCode::Invalid))?;
        let planting = self.planter.planting(input)?;
        Ok(Replanting::new(planting))
    }

    // The holder where it stands, the subtree, and the branch the step owns.
    pub async fn declare<T, D: Discovery<T>>(
        &self,
        call: &InverseCall<'_>,
        discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        let replanting = self.replanting(call.args())?;
        let planting = replanting.planting();

        let mut scopes = self.planter.find_reached(planting, discovery).await?;
        scopes.extend(self.reached.find_tree_targets(discovery, &[planting.tree()]).await?);
        Ok(Declared::new(scopes))
    }

    pub fn proves(&self, call: &InverseCall<'_>) -> bool {
        let Ok(replanting) = self.replanting(call.args()) else {
            return false;
        };

        let account = self.codec.account_scope(call.intent().caller());
        self.codec.proves(call.evidence(), &account, &replanting.proof())
    }

    pub async fn undo<T, L: Locked<T>>(
        &self,
        call: &InverseCall<'_>,
        locked: &mut L,
    ) -> Result<Undo, RuleError> {
        let replanting = self.replanting(call.args())?;
        let planting = replanting.planting();

        let rows = self.planter.find_holder(planting, HeldRows::new(), locked).await?;
        let proposed = self.planter.find_proposed(planting, locked).await?;
        let held = rows.stored(&self.codec)?;
        let empty = Roadmap::empty(planting.tree());
        let holder = held.roadmap(planting.tree()).unwrap_or(&empty);

        let undone = replanting
            .replant(holder, proposed)
            .map_err(|refusal| self.refusals.command_refusal(&refusal))?;

        match undone {
            Undone::Applied(changes) => {
                let account = self.codec.account_scope(call.intent().caller());
                Ok(Undo::Applied {
                    effects: self.codec.command_effects(&changes, &account, rows.stamps()),
                    write: self.codec.planted_writes(&changes),
                })
            }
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
    fn the_redo_is_proven_by_evidence_that_the_step_s_branch_is_unchanged_since_the_undo() {
        let binding = RoadmapBinding::new().unwrap();
        let codec = Arc::new(RecordCodec::new(binding.registry()).unwrap());
        let reached = Arc::new(ReachedScopes::new(Arc::clone(&codec)));
        let refusals = Arc::new(WireRefusals::new(binding.registry()).unwrap());
        let inverse = RedoCreateSubtree::new(Arc::clone(&codec), reached, refusals);

        let caller = AccountId::new("A").unwrap();
        let scope = codec.account_scope(&caller);
        let origin = Origin::Replica {
            replica: ReplicaId::new("rp_00000000000000000000000000000001").unwrap(),
            n: IntentNumber::new(1).unwrap(),
        };
        let epoch = Epoch::new("ep-1");
        let now = EpochMs::new(3000).unwrap();
        let intent = IntentView::new(&scope, &caller, &origin, now, &epoch, &[], &[]);
        let command = binding.registry().command_id("roadmap.redoCreateSubtree").unwrap();
        let args = Json::parse(br#"{"input":{"tree":"t_0000000000000001","root":"t_0000000000000001","step":"basics","subtree":"t_0000000000000002"}}"#).unwrap();
        let evidence = |evidence: &str| {
            let evidence = Json::parse(evidence.as_bytes()).unwrap();
            Evidence::parse(binding.registry(), &caller, &evidence).unwrap()
        };
        let unchanged = evidence(
            r#"{"expectedEpoch":"ep-1",
                "ownedFields":[{"target":{"scope":"tree/t_0000000000000001","t":"node","id":"basics","slot":{"kind":"field","name":"branch"}},"version":{"kind":"stamp","stamp":"2000:0:srv"}}],
                "unchangedCreatedRecords":[],
                "unchangedCreatedScopes":[]}"#,
        );
        let elsewhere = evidence(
            r#"{"expectedEpoch":"ep-1",
                "ownedFields":[{"target":{"scope":"tree/t_0000000000000001","t":"node","id":"advanced","slot":{"kind":"field","name":"branch"}},"version":{"kind":"stamp","stamp":"2000:0:srv"}}],
                "unchangedCreatedRecords":[],
                "unchangedCreatedScopes":[]}"#,
        );

        let proves = |evidence: &Evidence| {
            inverse.proves(&InverseCall::new(intent, command, &args, evidence))
        };

        assert_eq!([proves(&unchanged), proves(&elsewhere)], [true, false]);
    }
}

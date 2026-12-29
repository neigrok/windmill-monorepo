use product_roadmap::coach::ProposalState;
use product_roadmap::ids::ProposalId;
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, RoadmapAct};
use crate::coach::proposals::held_proposal::HeldProposals;
use crate::coach::records::coach_reading::CoachReading;
use crate::coach::records::record_refusal::RecordRefusal;
use crate::errors::ActError;
use crate::reading::RoadmapReading;

// The person does not want a proposal, and nothing is written to its roadmap.
#[derive(Clone)]
pub struct RejectProposal {
    proposal: ProposalId,
}

impl RejectProposal {
    pub fn new(proposal: ProposalId) -> RejectProposal {
        RejectProposal { proposal }
    }

    pub fn decision(
        &self,
        proposals: &HeldProposals,
    ) -> Decision<Result<ProposalState, RecordRefusal>> {
        let (held, tree) = match proposals.named(&self.proposal) {
            Ok(named) => named,
            Err(refusal) => return Decision::new(Err(refusal), None),
        };

        let settled = proposals.settled(held, tree);
        settled.unwrap_or_else(|| held.becoming(ProposalState::Rejected))
    }
}

impl RoadmapAct for RejectProposal {
    type Made = Result<ProposalState, RecordRefusal>;

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<Self::Made>, ActError> {
        let mut reading = RoadmapReading::new(desk.store())?;
        let proposals = CoachReading::new(&mut reading).proposals_beside(&self.proposal)?;

        Ok(self.decision(&proposals))
    }
}

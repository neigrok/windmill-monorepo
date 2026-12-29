use product_roadmap::coach::ProposalState;
use product_roadmap::ids::ProposalId;
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, RoadmapAct};
use crate::coach::proposals::held_proposal::{HeldProposal, HeldProposals};
use crate::coach::records::coach_reading::CoachReading;
use crate::coach::records::record_refusal::RecordRefusal;
use crate::coach::standing::StandingRoadmaps;
use crate::coach::standing_reading::{Extent, StandingReading};
use crate::errors::ActError;
use crate::reading::RoadmapReading;

// The person opens a proposal's review. One that its roadmap does not take any more is out of date from then on. Whether the roadmap was written since is asked only as it is applied.
#[derive(Clone)]
pub struct ReviewProposal {
    proposal: ProposalId,
}

impl ReviewProposal {
    pub fn new(proposal: ProposalId) -> ReviewProposal {
        ReviewProposal { proposal }
    }

    pub fn decision(
        &self,
        proposals: &HeldProposals,
        roadmaps: &StandingRoadmaps,
    ) -> Decision<Result<ProposalState, RecordRefusal>> {
        let refused = |refusal| Decision::new(Err(refusal), None);
        let (held, tree) = match proposals.named(&self.proposal) {
            Ok(named) => named,
            Err(refusal) => return refused(refusal),
        };
        if let Some(settled) = proposals.settled(held, tree) {
            return settled;
        }
        if let Err(refusal) = HeldProposal::refuse_closed(roadmaps, tree) {
            return refused(refusal);
        }

        match held.folded(roadmaps, tree) {
            Ok(Some(_)) => Decision::new(Ok(ProposalState::Pending), None),
            Ok(None) => held.becoming(ProposalState::Stale),
            Err(refusal) => refused(refusal),
        }
    }
}

impl RoadmapAct for ReviewProposal {
    type Made = Result<ProposalState, RecordRefusal>;

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<Self::Made>, ActError> {
        let mut reading = RoadmapReading::new(desk.store())?;
        let proposals = CoachReading::new(&mut reading).proposals_beside(&self.proposal)?;
        let (held, tree) = match proposals.named(&self.proposal) {
            Ok(named) => named,
            Err(refusal) => return Ok(Decision::new(Err(refusal), None)),
        };
        if let Some(settled) = proposals.settled(held, tree) {
            return Ok(settled);
        }

        let standing = StandingReading::new(Extent::Around(tree)).with_every_step();
        let roadmaps = standing.standing(&mut reading)?;
        Ok(self.decision(&proposals, &roadmaps))
    }
}

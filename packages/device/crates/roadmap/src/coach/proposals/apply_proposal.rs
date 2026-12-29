use device_kit::draft::Draft;
use product_roadmap::coach::ProposalState;
use product_roadmap::ids::ProposalId;
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, RoadmapAct};
use crate::coach::proposals::base::StampBook;
use crate::coach::proposals::held_proposal::{ApplyingRow, HeldProposal, HeldProposals};
use crate::coach::proposals::reduced::ReducedProposal;
use crate::coach::proposals::replaced_words::ReplacedWords;
use crate::coach::proposals::review_rows::ReviewRows;
use crate::coach::records::coach_reading::CoachReading;
use crate::coach::records::record_refusal::RecordRefusal;
use crate::coach::standing::{RoadmapCopy, StandingRoadmaps};
use crate::coach::standing_reading::{Extent, StandingReading};
use crate::drawn::RoadmapScope;
use crate::errors::ActError;
use crate::landing::LandingNote;
use crate::made_note::MadeNote;
use crate::reading::RoadmapReading;

// The person applies a proposal. Nobody else does: this is no act that a turn of Coach's can run. The first part of it says that it is applied, holds the words it takes the place of, and notes the parts that are left.
#[derive(Clone)]
pub struct ApplyProposal {
    proposal: ProposalId,
}

impl ApplyProposal {
    pub fn new(proposal: ProposalId) -> ApplyProposal {
        ApplyProposal { proposal }
    }

    pub fn decision(
        &self,
        proposals: &HeldProposals,
        roadmaps: &StandingRoadmaps,
        landing: LandingNote,
        made: MadeNote,
    ) -> Result<Decision<Result<ProposalState, RecordRefusal>>, ActError> {
        let refused = |refusal| Ok(Decision::new(Err(refusal), None));
        let (held, tree) = match proposals.named(&self.proposal) {
            Ok(named) => named,
            Err(refusal) => return refused(refusal),
        };
        if let Some(settled) = proposals.settled(held, tree) {
            return Ok(settled);
        }
        if let Err(refusal) = HeldProposal::refuse_closed(roadmaps, tree) {
            return refused(refusal);
        }

        // Over a roadmap that an earlier act is not done with, nobody can tell what the changes come to.
        if !made.is_finished() {
            return refused(RecordRefusal::RoadmapNotReady(tree));
        }
        let stamps = roadmaps.copy(tree).map(RoadmapCopy::stamps).unwrap_or_default();
        if StampBook::new(tree, stamps).has_moved(&held.base()) {
            return Ok(held.becoming(ProposalState::Stale));
        }
        let fold = match held.folded(roadmaps, tree) {
            Ok(Some(fold)) => fold,
            Ok(None) => return Ok(held.becoming(ProposalState::Stale)),
            Err(refusal) => return refused(refusal),
        };
        let Ok(after) = fold.roadmap() else {
            return refused(RecordRefusal::RoadmapUnavailable(tree));
        };

        let before = fold.before();
        let reduced = ReducedProposal::new(before, after, fold.recolors());
        let leaving = roadmaps.copy(tree).map_or(0, |copy| copy.leaving().len());
        if !reduced.fits(before, leaving) {
            return refused(RecordRefusal::FullRoadmap(tree));
        }

        let rows = ReviewRows::new(&held.changes()).recorded(Some(before));
        let replaced = roadmaps
            .copy(tree)
            .map(|copy| ReplacedWords::new(&rows, before, copy.workspaces()))
            .filter(|replaced| !replaced.is_empty());
        let landing = reduced.noted(landing);

        let mut made = made.with_left(reduced.into_parts()?);
        let first = made.next_part();
        let (scope, draft) = first.unwrap_or((RoadmapScope::Account, Draft::new()));
        let draft = draft.with_device_row(&ApplyingRow::key(held.id()), Some(ApplyingRow::row()));
        let draft = match landing {
            Some(landing) => draft.with_device_row(&LandingNote::key(tree), Some(landing.row())),
            None => draft,
        };
        let draft = match replaced {
            Some(replaced) => {
                draft.with_device_row(&ReplacedWords::key(held.id()), Some(replaced.row()))
            }
            None => draft,
        };
        let applied = Decision::new(Ok(ProposalState::Applied), Some((scope, draft)));
        Ok(applied.with_note(made))
    }
}

impl RoadmapAct for ApplyProposal {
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

        let standing = StandingReading::new(Extent::Around(tree)).with_stamps().with_every_step();
        let roadmaps = standing.standing(&mut reading)?;
        let landing = reading.note(tree)?;
        let made = reading.made_note(tree)?;
        self.decision(&proposals, &roadmaps, landing, made)
    }
}

use std::collections::BTreeSet;

use device_kit::draft::Draft;
use product_roadmap::coach::ProposalState;
use product_roadmap::ids::{ProposalId, TreeId};
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, RoadmapAct};
use crate::coach::proposals::held_proposal::{ApplyingRow, HeldProposal, HeldProposals};
use crate::coach::records::coach_reading::CoachReading;
use crate::drawn::RoadmapScope;
use crate::errors::ActError;
use crate::reading::RoadmapReading;

// Says of each proposal that this phone applied that it is, once all of it is written. One of a roadmap with parts still to come keeps its row until then. It makes known which it settled.
#[derive(Clone)]
pub struct SettleApplying;

impl SettleApplying {
    pub fn decision(
        &self,
        rows: &[String],
        proposals: &HeldProposals,
        unfinished: &BTreeSet<TreeId>,
    ) -> Decision<Vec<ProposalId>> {
        let mut draft = Draft::new();
        let mut settled = Vec::new();
        for key in rows {
            let id = ApplyingRow::proposal(key);
            let held = id.as_ref().and_then(|id| proposals.find(id));
            let tree = held.and_then(|held| held.proposal().tree());
            if tree.is_some_and(|tree| unfinished.contains(&tree)) {
                continue;
            }

            let state = held.map(|held| held.proposal().state());
            if let Some(held) = held.filter(|_| state != Some(ProposalState::Applied)) {
                draft = draft.with(HeldProposal::moved(held.id(), ProposalState::Applied));
            }
            draft = draft.with_device_row(key, None);
            settled.extend(id);
        }

        let written = (!draft.is_empty()).then_some((RoadmapScope::Account, draft));
        Decision::new(settled, written)
    }
}

impl RoadmapAct for SettleApplying {
    type Made = Vec<ProposalId>;

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<Self::Made>, ActError> {
        let mut reading = RoadmapReading::new(desk.store())?;
        let mut coach = CoachReading::new(&mut reading);
        let rows = coach.rows(ApplyingRow::KIND)?;
        if rows.is_empty() {
            return Ok(Decision::new(Vec::new(), None));
        }

        let rows: Vec<String> = rows.iter().map(|row| row.row_key().to_owned()).collect();
        let mut held = Vec::new();
        for id in rows.iter().filter_map(|key| ApplyingRow::proposal(key)) {
            held.extend(coach.proposal(&id)?);
        }
        let proposals = HeldProposals::new(held, BTreeSet::new());

        // A note that nobody can read is told of where it is to be finished.
        let unfinished = reading.unfinished()?;
        let unfinished = unfinished.iter().filter_map(|note| note.tree().ok()).collect();
        Ok(self.decision(&rows, &proposals, &unfinished))
    }
}

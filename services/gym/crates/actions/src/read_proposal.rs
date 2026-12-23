use std::collections::BTreeMap;

use binding::door::read_account::ReadAccount;
use domain::errors::{RecordRef, Refusal};
use domain::ids::{MovementId, RoutineProposalId};
use domain::proposal::{LineChange, RoutineProposal};
use domain::workout::LoggedSet;

use crate::errors::ReadFailure;
use crate::reads::ReadAction;

// A proposal, and how many sets were ever logged of each movement it would take out of the routine.
#[derive(Clone, Debug, PartialEq)]
pub struct ProposalRead {
    proposal: RoutineProposal,
    logged_counts: BTreeMap<MovementId, usize>,
}

impl ProposalRead {
    pub fn proposal(&self) -> &RoutineProposal {
        &self.proposal
    }

    pub fn logged_count(&self, movement: &MovementId) -> usize {
        self.logged_counts.get(movement).copied().unwrap_or_default()
    }
}

// A change to a routine as it stands, waiting or settled.
pub struct ReadProposalAction(RoutineProposalId);

impl ReadProposalAction {
    pub fn new(proposal: RoutineProposalId) -> Self {
        Self(proposal)
    }
}

impl ReadAction for ReadProposalAction {
    type Answer = ProposalRead;

    fn closes_stale(&self) -> bool {
        false
    }

    async fn read<A: ReadAccount>(&self, account: &mut A) -> Result<ProposalRead, ReadFailure> {
        let found: Vec<RoutineProposal> = account.find_by_ids(&[self.0.as_str()]).await?;
        let Some(proposal) = found.into_iter().next() else {
            let named = RecordRef::RoutineProposal(self.0.clone());
            return Err(Refusal::UnknownRecord(named).into());
        };

        let lines = proposal.proposal().changes().lines();
        let removed: Vec<MovementId> = lines
            .iter()
            .filter(|line| line.change() == LineChange::Removed)
            .map(|line| line.movement().clone())
            .collect();
        let trained = account.find_trained(&removed).await?;

        let mut logged_counts: BTreeMap<MovementId, usize> = BTreeMap::new();
        for movement in trained.iter().flat_map(|workout| workout.sets()).map(LoggedSet::movement) {
            *logged_counts.entry(movement.clone()).or_default() += 1;
        }
        Ok(ProposalRead {
            proposal,
            logged_counts,
        })
    }
}

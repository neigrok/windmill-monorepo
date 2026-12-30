use product_roadmap::coach::{CoachProposal, ProposalState};
use product_roadmap::ids::{MessageId, ProposalId, TreeId};

use crate::coach::proposals::held_proposal::HeldProposal;
use crate::coach::proposals::replaced_words::ReplacedWords;
use crate::coach::proposals::review_row::ReviewRow;
use crate::coach::proposals::review_rows::ReviewRows;
use crate::coach::records::coach_reading::CoachReading;
use crate::errors::ReadingError;
use crate::reading::RoadmapReading;

// A proposal under the answer that made it: how it stands, how much it asks for and the first of that. It says nothing of what applying it would cost, for that takes the whole roadmap to know.
#[derive(Clone, PartialEq)]
pub struct ProposalCard {
    id: ProposalId,
    message: Option<MessageId>,
    tree: TreeId,
    state: ProposalState,
    is_undone: bool,
    count: usize,
    first: Vec<ReviewRow>,
}

impl ProposalCard {
    // How many of its changes a card shows.
    const SHOWN: usize = 3;

    // None of one that names no roadmap, which nobody can decide on.
    pub fn read(
        reading: &mut RoadmapReading<'_, '_, '_>,
        proposal: &CoachProposal,
        state: ProposalState,
    ) -> Result<Option<ProposalCard>, ReadingError> {
        let Some(tree) = proposal.tree() else {
            return Ok(None);
        };

        let rows = ReviewRows::new(&HeldProposal::listed(proposal.changes()));
        let named = reading.named_in(tree, &rows.steps_named(), &rows.kinds_named())?;
        let mut first = rows.recorded(Some(&named));
        let count = first.len();
        first.truncate(ProposalCard::SHOWN);

        if state == ProposalState::Applied && !proposal.undone() {
            let words = CoachReading::new(reading).row(&ReplacedWords::key(proposal.id()))?;
            let words = words.as_ref().map(ReplacedWords::from_row);
            let over = |row: ReviewRow| row.applied(words.as_ref(), Some(&named));
            first = first.into_iter().map(over).collect();
        }
        Ok(Some(ProposalCard {
            id: proposal.id().clone(),
            message: proposal.message().cloned(),
            tree,
            state,
            is_undone: proposal.undone(),
            count,
            first,
        }))
    }

    pub fn id(&self) -> &ProposalId {
        &self.id
    }

    // The answer that made it.
    pub fn message(&self) -> Option<&MessageId> {
        self.message.as_ref()
    }

    pub fn tree(&self) -> TreeId {
        self.tree
    }

    pub fn state(&self) -> ProposalState {
        self.state
    }

    // Taken back on the web, for a phone takes none back.
    pub fn is_undone(&self) -> bool {
        self.is_undone
    }

    pub fn count(&self) -> usize {
        self.count
    }

    pub fn first(&self) -> &[ReviewRow] {
        &self.first
    }
}

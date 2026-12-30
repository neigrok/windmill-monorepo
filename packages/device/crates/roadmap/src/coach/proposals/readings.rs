use device_kit::acts::Held;
use product_roadmap::coach::ProposalState;
use product_roadmap::ids::{ProposalId, TreeId};
use sync_replica_sqlite::errors::TurnError;
use sync_replica_sqlite::function::{LentStore, ReadingFunction};

use crate::coach::proposals::held_proposal::ApplyingRow;
use crate::coach::proposals::replaced_words::ReplacedWords;
use crate::coach::proposals::review::ProposalReview;
use crate::coach::proposals::review_row::{NamedStep, ReviewRow};
use crate::coach::proposals::review_rows::ReviewRows;
use crate::coach::records::coach_reading::CoachReading;
use crate::coach::refusal::CoachRefusal;
use crate::coach::standing_reading::{Extent, StandingReading};
use crate::errors::{ReadingError, Unreadable};
use crate::reading::RoadmapReading;

// A proposal as a person reads it: what it asks for, how it stands, and once it is applied the words it took the place of.
pub struct OpenProposal {
    id: ProposalId,
    tree: TreeId,
    state: ProposalState,
    is_undone: bool,
    is_unfinished: bool,
    review: Option<Result<ProposalReview, CoachRefusal>>,
    recorded: Vec<ReviewRow>,
    deleted: Vec<NamedStep>,
    replaced: Option<ReplacedWords>,
}

impl OpenProposal {
    pub fn id(&self) -> &ProposalId {
        &self.id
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

    // Whether an act on its roadmap, this proposal's own Apply it may be, has parts still to write.
    pub fn is_unfinished(&self) -> bool {
        self.is_unfinished
    }

    // What applying it would do to the roadmap as that stands now, or why it cannot be. None of one that is decided.
    pub fn review(&self) -> Option<Result<&ProposalReview, &CoachRefusal>> {
        self.review.as_ref().map(Result::as_ref)
    }

    // What it asks for by its record alone, which a decided one is shown by.
    pub fn recorded(&self) -> &[ReviewRow] {
        &self.recorded
    }

    // The steps it names that were deleted since.
    pub fn deleted(&self) -> &[NamedStep] {
        &self.deleted
    }

    // None where it took the place of no words, or where another device applied it.
    pub fn replaced(&self) -> Option<&ReplacedWords> {
        self.replaced.as_ref()
    }
}

#[derive(Clone)]
pub struct ReadProposal {
    proposal: ProposalId,
}

impl ReadProposal {
    pub fn new(proposal: ProposalId) -> ReadProposal {
        ReadProposal { proposal }
    }

    fn read(
        self,
        reading: &mut RoadmapReading<'_, '_, '_>,
    ) -> Result<Option<Held<OpenProposal>>, ReadingError> {
        let proposals = CoachReading::new(reading).proposals_beside(&self.proposal)?;
        let Ok((held, tree)) = proposals.named(&self.proposal) else {
            return Ok(None);
        };

        let roadmaps = StandingReading::new(Extent::Around(tree)).standing(reading)?;
        let is_unfinished = !reading.made_note(tree)?.is_finished();
        let replaced = CoachReading::new(reading).row(&ReplacedWords::key(held.id()))?;

        let state = proposals.shown(held);
        let changes = held.changes();
        let rows = ReviewRows::new(&changes);
        let is_pending = state == ProposalState::Pending;
        let is_record = state == ProposalState::Applied && !held.proposal().undone();
        let opened = roadmaps.open(&tree.text(), Some(tree));

        let replaced = replaced.as_ref().map(ReplacedWords::from_row);
        let roadmap = roadmaps.account().roadmap(tree);
        let mut recorded = rows.recorded(roadmap);
        if is_record {
            let applied = |row: ReviewRow| row.applied(replaced.as_ref(), roadmap);
            recorded = recorded.into_iter().map(applied).collect();
        }
        let open = OpenProposal {
            id: held.id().clone(),
            tree,
            state,
            is_undone: held.proposal().undone(),
            is_unfinished,
            review: is_pending.then(|| ProposalReview::new(&roadmaps, tree, &changes)),
            recorded,
            deleted: opened.map(|opened| rows.deleted(&opened)).unwrap_or_default(),
            replaced,
        };
        Ok(Some(Held::new(reading.binding().cloned(), open)))
    }
}

impl ReadingFunction for ReadProposal {
    type Answer = Result<Option<Held<OpenProposal>>, Unreadable>;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Self::Answer, TurnError> {
        let open = RoadmapReading::new(store).and_then(|mut reading| self.read(&mut reading));

        ReadingError::answered(open)
    }
}

// The proposal that waits for the person, if a roadmap has one.
#[derive(Clone)]
pub struct ReadPendingProposal {
    tree: TreeId,
}

impl ReadPendingProposal {
    pub fn new(tree: TreeId) -> ReadPendingProposal {
        ReadPendingProposal { tree }
    }
}

impl ReadingFunction for ReadPendingProposal {
    type Answer = Result<Option<ProposalId>, Unreadable>;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Self::Answer, TurnError> {
        let pending = RoadmapReading::new(store).and_then(|mut reading| {
            let proposals = CoachReading::new(&mut reading).proposals_about(self.tree)?;
            let pending = proposals.pending(self.tree);
            let pending = pending.filter(|held| !proposals.is_applying(held.id()));
            Ok(pending.map(|held| held.id().clone()))
        });

        ReadingError::answered(pending)
    }
}

// Whether the phone applied a proposal whose record does not say so yet.
#[derive(Clone)]
pub struct ReadApplying;

impl ReadingFunction for ReadApplying {
    type Answer = Result<bool, Unreadable>;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Self::Answer, TurnError> {
        let is_applying = RoadmapReading::new(store).and_then(|mut reading| {
            let rows = CoachReading::new(&mut reading).rows(ApplyingRow::KIND)?;
            Ok(!rows.is_empty())
        });

        ReadingError::answered(is_applying)
    }
}

use std::cmp::Reverse;

use product_roadmap::coach::{CoachMessage, CoachThread, ProposalState};
use product_roadmap::ids::{ProposalId, TreeId};
use product_roadmap::time::EpochMillis;
use sync_core::json::Json;

use crate::coach::proposals::held_proposal::HeldProposals;
use crate::coach::proposals::review_rows::ReviewRows;

// The proposal a conversation made last, with how many things a person would count in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MadeProposal {
    id: ProposalId,
    changes: usize,
    state: ProposalState,
    is_undone: bool,
}

impl MadeProposal {
    pub fn id(&self) -> &ProposalId {
        &self.id
    }

    pub fn changes(&self) -> usize {
        self.changes
    }

    pub fn state(&self) -> ProposalState {
        self.state
    }

    // Taken back on the web, for a phone takes none back.
    pub fn is_undone(&self) -> bool {
        self.is_undone
    }
}

// One conversation as the list of them shows it.
#[derive(Clone, PartialEq)]
pub struct HistoryRow {
    thread: CoachThread,
    // Of its latest message.
    at: Option<EpochMillis>,
    is_of_new_step: bool,
    proposal: Option<MadeProposal>,
}

impl HistoryRow {
    // The ability that a turn asked from the form of a new step says it was told of.
    const DRAFT: &'static str = "draft";

    fn new(
        thread: CoachThread,
        messages: &[CoachMessage],
        proposals: &HeldProposals,
    ) -> HistoryRow {
        let of_thread = || messages.iter().filter(|said| said.thread() == Some(thread.id()));
        let calls = of_thread().filter_map(CoachMessage::calls);
        let calls = calls.filter_map(|calls| Json::parse(calls.as_str().as_bytes()).ok());
        let mut calls = calls.flat_map(|calls| calls.as_array().unwrap_or_default().to_vec());
        let is_of_new_step =
            calls.any(|call| call.get("ability").and_then(Json::as_str) == Some(HistoryRow::DRAFT));

        let last = proposals.of_thread(thread.id()).last().copied();
        let last = last.map(|held| MadeProposal {
            id: held.id().clone(),
            changes: ReviewRows::new(&held.changes()).count(),
            state: proposals.shown(held),
            is_undone: held.proposal().undone(),
        });
        HistoryRow {
            at: of_thread().filter_map(CoachMessage::at).max(),
            is_of_new_step,
            proposal: last,
            thread,
        }
    }

    pub fn thread(&self) -> &CoachThread {
        &self.thread
    }

    pub fn at(&self) -> Option<EpochMillis> {
        self.at
    }

    pub fn is_of_new_step(&self) -> bool {
        self.is_of_new_step
    }

    pub fn proposal(&self) -> Option<&MadeProposal> {
        self.proposal.as_ref()
    }
}

// Every conversation the person has, the newest first: those about the roadmap they are in, and the others.
#[derive(Clone, PartialEq)]
pub struct History {
    current: Vec<HistoryRow>,
    other: Vec<HistoryRow>,
}

impl History {
    pub fn new(
        threads: Vec<CoachThread>,
        messages: &[CoachMessage],
        proposals: &HeldProposals,
        current: Option<TreeId>,
    ) -> History {
        let rows = threads.into_iter();
        let mut rows: Vec<HistoryRow> =
            rows.map(|thread| HistoryRow::new(thread, messages, proposals)).collect();
        // One without a message is last.
        rows.sort_by_key(|row| (Reverse(row.at), row.thread.id().clone()));

        let is_current = |row: &HistoryRow| current.is_some() && row.thread.tree() == current;
        let (current, other) = rows.into_iter().partition(is_current);
        History { current, other }
    }

    pub fn current(&self) -> &[HistoryRow] {
        &self.current
    }

    pub fn other(&self) -> &[HistoryRow] {
        &self.other
    }
}

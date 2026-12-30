use std::cmp::Ordering;
use std::collections::BTreeSet;

use device_kit::draft::{Draft, RecordWrite};
use product_roadmap::coach::{CoachProposal, Payload, ProposalState};
use product_roadmap::ids::{ProposalId, ThreadId, TreeId};
use product_roadmap::time::RecordStamp;
use sync_core::id::RecordId;
use sync_core::json::{Json, ObjectBuilder};

use crate::acts::act::Decision;
use crate::coach::proposals::fold::ProposalFold;
use crate::coach::refusal::RefusalCode;
use crate::coach::standing::StandingRoadmaps;
use crate::drawn::{DrawnRecord, RoadmapScope};

// Why a person's word on a proposal writes nothing, told before anything is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProposalRefusal {
    Gone(ProposalId),
    // What it is about is no roadmap of the person's any more.
    GoneRoadmap(TreeId),
    // Not all of it is here yet.
    RoadmapUnavailable(TreeId),
    // Something that waits stands in the way: a delete that can still be undone, or the rest of what an earlier act writes.
    RoadmapNotReady(TreeId),
    // The new steps and links do not fit beside those that are there until the others go.
    FullRoadmap(TreeId),
}

// The row that is written with the first of what an Apply writes: from then on the person has applied the proposal, whatever its record says yet.
pub struct ApplyingRow;

impl ApplyingRow {
    pub const KIND: &'static str = "applying";

    pub fn key(proposal: &ProposalId) -> String {
        format!("{}:{}", ApplyingRow::KIND, proposal.as_str())
    }

    pub fn proposal(key: &str) -> Option<ProposalId> {
        let proposal = key.strip_prefix(ApplyingRow::KIND)?.strip_prefix(':')?;

        ProposalId::new(proposal).ok()
    }

    pub fn row() -> Json {
        ObjectBuilder::new().json("stamp", Json::Null).object()
    }
}

// A proposal as the phone draws it, with when it was made.
#[derive(Clone, PartialEq)]
pub struct HeldProposal {
    proposal: CoachProposal,
    born: RecordStamp,
}

impl HeldProposal {
    pub fn new(proposal: CoachProposal, born: RecordStamp) -> HeldProposal {
        HeldProposal { proposal, born }
    }

    pub fn id(&self) -> &ProposalId {
        self.proposal.id()
    }

    pub fn proposal(&self) -> &CoachProposal {
        &self.proposal
    }

    // The changes it keeps, and none of what cannot be read as such.
    pub fn changes(&self) -> Vec<Json> {
        HeldProposal::listed(self.proposal.changes())
    }

    pub fn base(&self) -> Vec<Json> {
        HeldProposal::listed(self.proposal.base())
    }

    // Its one word that a decision changes.
    pub fn moved(id: &ProposalId, state: ProposalState) -> RecordWrite {
        let write = RecordWrite::update(DrawnRecord::PROPOSAL, RecordId::named(id.as_str()));

        write.with_value("state", Json::String(state.name().into()))
    }

    pub fn becoming(
        &self,
        state: ProposalState,
    ) -> Decision<Result<ProposalState, ProposalRefusal>> {
        let draft = Draft::new().with(HeldProposal::moved(self.id(), state));

        Decision::new(Ok(state), Some((RoadmapScope::Account, draft)))
    }

    // A roadmap that is still on its way may take it yet, and one that is gone never will.
    pub fn refuse_closed(roadmaps: &StandingRoadmaps, tree: TreeId) -> Result<(), ProposalRefusal> {
        match roadmaps.open(&tree.text(), None) {
            Ok(_) => Ok(()),
            Err(refusal) if refusal.code() == RefusalCode::RoadmapUnavailable => {
                Err(ProposalRefusal::RoadmapUnavailable(tree))
            }
            Err(_) => Err(ProposalRefusal::GoneRoadmap(tree)),
        }
    }

    // Its changes over the roadmap as that stands now, and none where the roadmap does not take them any more. What does not fit only beside a delete that can still be undone has to wait for that to be over.
    pub fn folded<'r>(
        &self,
        roadmaps: &'r StandingRoadmaps,
        tree: TreeId,
    ) -> Result<Option<ProposalFold<'r>>, ProposalRefusal> {
        let changes = self.changes();
        let refusal = match ProposalFold::of_record(roadmaps, tree, &changes) {
            Ok(fold) => return Ok(Some(fold)),
            Err(refusal) => refusal,
        };
        if refusal.code() != RefusalCode::OverLimit {
            return Ok(None);
        }

        let settled = roadmaps.clone().without_leaving();
        match ProposalFold::of_record(&settled, tree, &changes) {
            Ok(_) => Err(ProposalRefusal::RoadmapNotReady(tree)),
            Err(_) => Ok(None),
        }
    }

    // What a list of a record holds, and nothing of one that cannot be read.
    pub fn listed(payload: Option<&Payload>) -> Vec<Json> {
        let read = payload.and_then(|payload| Json::parse(payload.as_str().as_bytes()).ok());

        read.as_ref().and_then(Json::as_array).unwrap_or_default().to_vec()
    }
}

// Proposals in the order they were made, and those of them that this phone has applied.
#[derive(Clone, Default)]
pub struct HeldProposals {
    held: Vec<HeldProposal>,
    applying: BTreeSet<ProposalId>,
}

impl HeldProposals {
    pub fn new(held: Vec<HeldProposal>, applying: BTreeSet<ProposalId>) -> HeldProposals {
        let mut held = held;
        held.sort_by(HeldProposals::in_order);
        held.dedup_by(|one, other| one.id() == other.id());

        HeldProposals { held, applying }
    }

    pub fn find(&self, id: &ProposalId) -> Option<&HeldProposal> {
        self.held.iter().find(|held| held.id() == id)
    }

    // One a decision can be about, with its roadmap.
    pub fn named(&self, id: &ProposalId) -> Result<(&HeldProposal, TreeId), ProposalRefusal> {
        let held = self.find(id);
        let held = held.and_then(|held| Some((held, held.proposal.tree()?)));

        held.ok_or(ProposalRefusal::Gone(id.clone()))
    }

    // The decision that is made already: only the pending one of its roadmap moves, and one that was overtaken is told so.
    pub fn settled(
        &self,
        held: &HeldProposal,
        tree: TreeId,
    ) -> Option<Decision<Result<ProposalState, ProposalRefusal>>> {
        if self.is_applying(held.id()) {
            return Some(Decision::new(Ok(ProposalState::Applied), None));
        }
        let state = held.proposal.state();
        if state != ProposalState::Pending {
            return Some(Decision::new(Ok(state), None));
        }

        let pending = self.pending(tree).map(HeldProposal::id);
        (pending != Some(held.id())).then(|| held.becoming(ProposalState::Replaced))
    }

    pub fn of_thread(&self, thread: &ThreadId) -> Vec<&HeldProposal> {
        self.held.iter().filter(|held| held.proposal.thread() == Some(thread)).collect()
    }

    // The one a roadmap has. Two phones may each have made one before they met, and the one made last is it.
    pub fn pending(&self, tree: TreeId) -> Option<&HeldProposal> {
        self.every_pending(tree).last().copied()
    }

    pub fn every_pending(&self, tree: TreeId) -> Vec<&HeldProposal> {
        let about = self.held.iter().filter(|held| held.proposal.tree() == Some(tree));

        about.filter(|held| held.proposal.state() == ProposalState::Pending).collect()
    }

    pub fn is_applying(&self, id: &ProposalId) -> bool {
        self.applying.contains(id)
    }

    // How one stands for the person, before its record says so.
    pub fn shown(&self, held: &HeldProposal) -> ProposalState {
        if self.is_applying(held.id()) {
            return ProposalState::Applied;
        }

        let state = held.proposal.state();
        let pending = held.proposal.tree().and_then(|tree| self.pending(tree));
        let is_overtaken = pending.is_some_and(|pending| pending.id() != held.id());
        match state == ProposalState::Pending && is_overtaken {
            true => ProposalState::Replaced,
            false => state,
        }
    }

    fn in_order(one: &HeldProposal, other: &HeldProposal) -> Ordering {
        one.born.cmp(&other.born).then_with(|| one.id().cmp(other.id()))
    }
}

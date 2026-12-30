use std::sync::Arc;

use device_app::entry::Entry;
use device_app::report::CallName;
use device_app::turn::{Answer, End, Turn};
use device_kit::acts::Held;
use device_roadmap::coach::proposals::held_proposal::ProposalRefusal;
use device_roadmap::coach::proposals::readings::OpenProposal;
use device_roadmap::coach::proposals::replaced_words::WordsBefore;
use device_roadmap::coach::proposals::review_row::{
    Follower, NamedStep, RemovalCost, ReviewRow, RowHeadline, Touched,
};
use device_roadmap::coach::room::proposal_card::ProposalCard;
use product_roadmap::coach::ProposalState;
use product_roadmap::ids::{ProposalId, StepId};
use product_roadmap::records::{Hue, MarkStatus};

use crate::device::Device;
use crate::roadmap::{RoadmapCountsOut, RoadmapHue};
use crate::roadmap_coach::HeldRoadmapConversation;
use crate::roadmap_step::StepLinkOut;
use crate::turn::{FailureOut, TurnOut};

// What Coach proposes to do to a roadmap, which the person alone decides.
#[uniffi::export]
impl Device {
    // For its review, or for the record of one that is applied. One that the roadmap no longer takes is out of date from here on.
    pub fn open_roadmap_proposal(
        &self,
        conversation: Arc<HeldRoadmapConversation>,
        proposal: String,
    ) -> RoadmapProposalReadOut {
        let (opened, turn) = match ProposalId::new(&proposal) {
            Ok(proposal) => self.0.open_proposal(&conversation.0, proposal),
            Err(_) => (Some(None), Turn::default()),
        };

        RoadmapProposalReadOut {
            opened: match opened {
                Some(Some(open)) => OpenedProposalOut::Read {
                    proposal: Arc::new(HeldRoadmapProposal(open)),
                },
                Some(None) => OpenedProposalOut::Gone,
                None => OpenedProposalOut::NotRead,
            },
            turn: TurnOut::from(&turn),
        }
    }

    // By the person's word over the review they read.
    pub fn apply_roadmap_proposal(&self, proposal: Arc<HeldRoadmapProposal>) -> ProposalAnswerOut {
        ProposalAnswerOut::or_mistaken("roadmap.apply_proposal", || {
            Some(self.0.apply_proposal(&proposal.0))
        })
    }

    pub fn reject_roadmap_proposal(
        &self,
        conversation: Arc<HeldRoadmapConversation>,
        proposal: String,
    ) -> ProposalAnswerOut {
        ProposalAnswerOut::or_mistaken("roadmap.reject_proposal", || {
            let proposal = ProposalId::new(&proposal).ok()?;

            Some(self.0.reject_proposal(&conversation.0, proposal))
        })
    }
}

#[derive(uniffi::Record)]
#[uniffi(name = "RoadmapProposalAnswer")]
pub struct ProposalAnswerOut {
    pub end: ProposalEndOut,
    pub turn: TurnOut,
}

#[derive(Debug, PartialEq, uniffi::Enum)]
#[uniffi(name = "RoadmapProposalEnd")]
pub enum ProposalEndOut {
    // How it stands from then on, which another device or a newer proposal may have decided before.
    Done { state: RoadmapProposalState },
    Refused { why: RoadmapProposalRefusal },
    NotWritten,
    // Whether it was written shows once it is read again.
    NotKnown,
}

impl ProposalAnswerOut {
    // The app hands back an id it was given, so one that cannot be is a mistake of its own.
    fn or_mistaken(
        call: &'static str,
        act: impl FnOnce() -> Option<Answer<ProposalRefusal, ProposalState>>,
    ) -> ProposalAnswerOut {
        let answered = Entry::new().run(CallName::new(call), || {
            act().map(|answer| ProposalAnswerOut::from(&answer))
        });
        let turn = match answered {
            Ok(Some(answer)) => return answer,
            Ok(None) => Turn::default(),
            Err(report) => Turn::default().with_report(report),
        };

        ProposalAnswerOut {
            end: ProposalEndOut::NotWritten,
            turn: TurnOut::from(&turn),
        }
    }
}

impl From<&Answer<ProposalRefusal, ProposalState>> for ProposalAnswerOut {
    fn from(answer: &Answer<ProposalRefusal, ProposalState>) -> Self {
        let end = match answer.end() {
            End::Done(state) => ProposalEndOut::Done {
                state: RoadmapProposalState::from(*state),
            },
            End::Refused(refusal) => ProposalEndOut::Refused {
                why: RoadmapProposalRefusal::from(refusal),
            },
            End::NotWritten => ProposalEndOut::NotWritten,
            End::NotKnown => ProposalEndOut::NotKnown,
        };

        ProposalAnswerOut {
            end,
            turn: TurnOut::from(answer.turn()),
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Enum)]
pub enum RoadmapProposalState {
    Pending,
    Rejected,
    // The roadmap changed since, and takes it no longer.
    Stale,
    // By a newer one over the same roadmap.
    Replaced,
    Applied,
}

impl From<ProposalState> for RoadmapProposalState {
    fn from(state: ProposalState) -> Self {
        match state {
            ProposalState::Pending => RoadmapProposalState::Pending,
            ProposalState::Rejected => RoadmapProposalState::Rejected,
            ProposalState::Stale => RoadmapProposalState::Stale,
            ProposalState::Replaced => RoadmapProposalState::Replaced,
            ProposalState::Applied => RoadmapProposalState::Applied,
        }
    }
}

// Why nothing was written of a proposal, or why it cannot be applied yet.
#[derive(Debug, PartialEq, uniffi::Enum)]
pub enum RoadmapProposalRefusal {
    Gone,
    RoadmapGone,
    // Not all of the roadmap is here yet.
    RoadmapArriving,
    // A delete that can still be undone stands in the way, or an earlier act that is not all written.
    RoadmapBusy,
    // The new steps and links do not fit beside those that are there.
    RoadmapFull,
}

impl From<&ProposalRefusal> for RoadmapProposalRefusal {
    fn from(refusal: &ProposalRefusal) -> Self {
        match refusal {
            ProposalRefusal::GoneRoadmap(_) => RoadmapProposalRefusal::RoadmapGone,
            ProposalRefusal::RoadmapUnavailable(_) => RoadmapProposalRefusal::RoadmapArriving,
            ProposalRefusal::RoadmapNotReady(_) => RoadmapProposalRefusal::RoadmapBusy,
            ProposalRefusal::FullRoadmap(_) => RoadmapProposalRefusal::RoadmapFull,
            ProposalRefusal::Gone(_) => RoadmapProposalRefusal::Gone,
        }
    }
}

// A proposal under the answer that made it.
#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "RoadmapProposalCard")]
pub struct RoadmapProposalCardOut {
    pub id: String,
    pub roadmap: String,
    pub state: RoadmapProposalState,
    // Taken back on the web, for a phone takes none back.
    pub is_undone: bool,
    // How many changes it asks for, of which the card shows the first.
    pub count: u32,
    pub first: Vec<ProposedChangeOut>,
}

impl From<&ProposalCard> for RoadmapProposalCardOut {
    fn from(card: &ProposalCard) -> Self {
        RoadmapProposalCardOut {
            id: card.id().as_str().to_owned(),
            roadmap: card.tree().text(),
            state: RoadmapProposalState::from(card.state()),
            is_undone: card.is_undone(),
            count: card.count() as u32,
            first: card.first().iter().map(ProposedChangeOut::from).collect(),
        }
    }
}

// All that a proposal does to one step or one kind, in one line.
#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "ProposedChange")]
pub struct ProposedChangeOut {
    // The name of the step or the kind.
    pub label: String,
    pub headline: ProposedHeadline,
}

impl From<&ReviewRow> for ProposedChangeOut {
    fn from(row: &ReviewRow) -> Self {
        ProposedChangeOut {
            label: row.label().to_owned(),
            headline: ProposedHeadline::from(row.headline()),
        }
    }
}

// What is said first of a step or a kind that a proposal changes.
#[derive(Debug, PartialEq, uniffi::Enum)]
pub enum ProposedHeadline {
    AddsKind,
    // None of a name before where this phone never had it.
    RenamesKind { from: Option<String> },
    RecolorsKind,
    Adds,
    Splits { parts: u32 },
    Removes,
    TakesIn { step: String },
    Follows { step: ProposedStepOut },
    FollowsSeveral { steps: u32 },
    Leaves { step: String },
    LeavesSeveral { steps: u32 },
    Renames { from: Option<String> },
    Describes,
    ChangesLinks,
    Moves { kind: String },
    MarksDone,
    MarksNotDone,
}

impl From<RowHeadline<'_>> for ProposedHeadline {
    fn from(headline: RowHeadline<'_>) -> Self {
        match headline {
            RowHeadline::AddsKind => ProposedHeadline::AddsKind,
            RowHeadline::RenamesKind { from } => ProposedHeadline::RenamesKind {
                from: from.map(str::to_owned),
            },
            RowHeadline::RecolorsKind => ProposedHeadline::RecolorsKind,
            RowHeadline::Adds => ProposedHeadline::Adds,
            RowHeadline::Splits { parts } => ProposedHeadline::Splits {
                parts: parts as u32,
            },
            RowHeadline::Removes => ProposedHeadline::Removes,
            RowHeadline::TakesIn { step } => ProposedHeadline::TakesIn {
                step: step.to_owned(),
            },
            RowHeadline::Follows { step } => ProposedHeadline::Follows {
                step: ProposedStepOut::from(step),
            },
            RowHeadline::FollowsSeveral { steps } => ProposedHeadline::FollowsSeveral {
                steps: steps as u32,
            },
            RowHeadline::Leaves { step } => ProposedHeadline::Leaves {
                step: step.to_owned(),
            },
            RowHeadline::LeavesSeveral { steps } => ProposedHeadline::LeavesSeveral {
                steps: steps as u32,
            },
            RowHeadline::Renames { from } => ProposedHeadline::Renames {
                from: from.map(str::to_owned),
            },
            RowHeadline::Describes => ProposedHeadline::Describes,
            RowHeadline::ChangesLinks => ProposedHeadline::ChangesLinks,
            RowHeadline::Moves { kind } => ProposedHeadline::Moves {
                kind: kind.to_owned(),
            },
            RowHeadline::MarksDone => ProposedHeadline::MarksDone,
            RowHeadline::MarksNotDone => ProposedHeadline::MarksNotDone,
        }
    }
}

// A step that a change names beside its own.
#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "ProposedStep")]
pub struct ProposedStepOut {
    pub label: String,
    // One that the proposal adds.
    pub is_new: bool,
}

impl From<&NamedStep> for ProposedStepOut {
    fn from(step: &NamedStep) -> Self {
        ProposedStepOut {
            label: step.label().to_owned(),
            is_new: step.is_added(),
        }
    }
}

#[derive(uniffi::Record)]
#[uniffi(name = "RoadmapProposalRead")]
pub struct RoadmapProposalReadOut {
    pub opened: OpenedProposalOut,
    pub turn: TurnOut,
}

#[derive(uniffi::Enum)]
#[uniffi(name = "OpenedRoadmapProposal")]
pub enum OpenedProposalOut {
    Read { proposal: Arc<HeldRoadmapProposal> },
    // It went with its conversation or with its roadmap.
    Gone,
    NotRead,
}

// A proposal at one moment, as its review or its record shows it. Applying it is over what was read here.
#[derive(uniffi::Object)]
pub struct HeldRoadmapProposal(pub(crate) Held<OpenProposal>);

#[uniffi::export]
impl HeldRoadmapProposal {
    pub fn read(&self) -> Result<RoadmapProposalOut, FailureOut> {
        FailureOut::or_read("roadmap.proposal", || {
            RoadmapProposalOut::from(self.0.shown())
        })
    }
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "RoadmapProposal")]
pub struct RoadmapProposalOut {
    pub id: String,
    pub roadmap: String,
    pub state: RoadmapProposalState,
    pub is_undone: bool,
    // Whether this phone still writes the rest of what was applied to its roadmap.
    pub is_unfinished: bool,
    // Whether its roadmap is on this phone, to be drawn.
    pub has_graph: bool,
    // Why one that waits cannot be applied yet, or any more.
    pub refusal: Option<RoadmapProposalRefusal>,
    // How far the roadmap would be. None of one that cannot be applied, or is decided.
    pub after: Option<RoadmapCountsOut>,
    pub changes: Vec<ProposedDetailsOut>,
    // The names of the steps it speaks of that were deleted since.
    pub deleted: Vec<String>,
}

impl From<&OpenProposal> for RoadmapProposalOut {
    fn from(open: &OpenProposal) -> Self {
        let standing = open.review().and_then(Result::ok);
        let rows = standing.map_or(open.recorded(), |review| review.rows());

        RoadmapProposalOut {
            id: open.id().as_str().to_owned(),
            roadmap: open.tree().text(),
            state: RoadmapProposalState::from(open.state()),
            is_undone: open.is_undone(),
            is_unfinished: open.is_unfinished(),
            has_graph: !open.steps().is_empty(),
            refusal: open.review().and_then(Result::err).map(RoadmapProposalRefusal::from),
            after: standing.map(|review| RoadmapCountsOut {
                done: review.done() as u32,
                total: review.total() as u32,
            }),
            changes: rows.iter().map(|row| ProposedDetailsOut::new(row, open)).collect(),
            deleted: open.deleted().iter().map(|step| step.label().to_owned()).collect(),
        }
    }
}

// All that a proposal does to one step or one kind.
#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "ProposedDetails")]
pub struct ProposedDetailsOut {
    pub change: ProposedChangeOut,
    pub touched: ProposedSubject,
    pub is_removed: bool,
    // Its name before.
    pub renamed: Option<String>,
    pub described: Option<RewrittenOut>,
    pub has_new_links: bool,
    // What the kind is called that the step comes to be of.
    pub kind: Option<String>,
    // The steps it follows from then on, and those it follows no more.
    pub requires: Vec<ProposedStepOut>,
    pub drops: Vec<ProposedStepOut>,
    pub is_marked_done: Option<bool>,
    // The steps that fold into it, and those it splits into.
    pub merged: Vec<GoneStepOut>,
    pub parts: Vec<ProposedStepOut>,
    pub hue: Option<RecoloredOut>,
    pub cost: Option<RemovalCostOut>,
    // Of a step that follows another no more: how many open once it is done.
    pub unlocks: Option<u32>,
    // What the person has under it that goes, or that something else takes the place of.
    pub before: Option<WordsBeforeOut>,
}

impl ProposedDetailsOut {
    fn new(row: &ReviewRow, open: &OpenProposal) -> ProposedDetailsOut {
        let before = |step: &StepId| {
            let replaced = open.replaced().and_then(|replaced| replaced.step(step));
            replaced.map(WordsBeforeOut::from)
        };
        let steps = |steps: &[NamedStep]| steps.iter().map(ProposedStepOut::from).collect();
        let merged = row.merged().iter().map(|step| GoneStepOut {
            label: step.label().to_owned(),
            before: before(step.id()),
        });

        ProposedDetailsOut {
            change: ProposedChangeOut::from(row),
            touched: ProposedSubject::from(row.touched()),
            is_removed: row.is_removed(),
            renamed: row.renamed().map(str::to_owned),
            described: row.described().map(|(from, to)| RewrittenOut {
                from: from.to_owned(),
                to: to.to_owned(),
            }),
            has_new_links: row.has_new_links(),
            kind: row.kind().map(|(_, label)| label.to_owned()),
            requires: steps(row.requires()),
            drops: steps(row.drops()),
            is_marked_done: row.status().map(|status| match status {
                MarkStatus::Complete => true,
                MarkStatus::Unmarked => false,
            }),
            merged: merged.collect(),
            parts: steps(row.parts()),
            hue: row.hue().map(RecoloredOut::from),
            cost: row.cost().map(RemovalCostOut::from),
            unlocks: row.unlocks().map(|unlocks| unlocks as u32),
            before: row.touched().step().and_then(before),
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Enum)]
pub enum ProposedSubject {
    Step { id: String },
    Kind { id: String },
}

impl From<&Touched> for ProposedSubject {
    fn from(touched: &Touched) -> Self {
        match touched {
            Touched::Step(step) => ProposedSubject::Step {
                id: step.as_str().to_owned(),
            },
            Touched::Kind(kind) => ProposedSubject::Kind {
                id: kind.as_str().to_owned(),
            },
        }
    }
}

// Words before a change of them, and after it.
#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "Rewritten")]
pub struct RewrittenOut {
    pub from: String,
    pub to: String,
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "Recolored")]
pub struct RecoloredOut {
    pub from: Option<RoadmapHue>,
    pub to: RoadmapHue,
}

impl From<(Option<Hue>, Hue)> for RecoloredOut {
    fn from((from, to): (Option<Hue>, Hue)) -> Self {
        RecoloredOut {
            from: from.map(RoadmapHue::from),
            to: RoadmapHue::from(to),
        }
    }
}

// A step that folds into another.
#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "GoneStep")]
pub struct GoneStepOut {
    pub label: String,
    pub before: Option<WordsBeforeOut>,
}

// What it costs that a step goes.
#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "RemovalCost")]
pub struct RemovalCostOut {
    // Whether its done mark goes with it.
    pub is_done: bool,
    pub followers: Vec<FollowerOut>,
}

impl From<&RemovalCost> for RemovalCostOut {
    fn from(cost: &RemovalCost) -> Self {
        RemovalCostOut {
            is_done: cost.is_done(),
            followers: cost.followers().iter().map(FollowerOut::from).collect(),
        }
    }
}

// A step that followed one that goes, and what it follows then.
#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "Follower")]
pub struct FollowerOut {
    pub label: String,
    pub follows: Vec<String>,
}

impl From<&Follower> for FollowerOut {
    fn from(follower: &Follower) -> Self {
        let follows = follower.follows().iter();

        FollowerOut {
            label: follower.step().label().to_owned(),
            follows: follows.map(|step| step.label().to_owned()).collect(),
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "WordsBefore")]
pub struct WordsBeforeOut {
    pub description: String,
    pub note: String,
    pub subtasks: Vec<String>,
    // Those that everybody sees, and the person's own.
    pub shared_links: Vec<StepLinkOut>,
    pub own_links: Vec<StepLinkOut>,
}

impl From<&WordsBefore> for WordsBeforeOut {
    fn from(words: &WordsBefore) -> Self {
        WordsBeforeOut {
            description: words.description().to_owned(),
            note: words.note().to_owned(),
            subtasks: words.subtasks().to_vec(),
            shared_links: words.shared().iter().map(StepLinkOut::from).collect(),
            own_links: words.links().iter().map(StepLinkOut::from).collect(),
        }
    }
}

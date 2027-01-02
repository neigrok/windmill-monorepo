use std::error::Error;
use std::fmt;
use std::ops::RangeInclusive;

use crate::coach::MessageState;
use crate::ids::{
    AccountId, FolderId, GestureId, KindId, MessageId, ProposalId, RequestId, StepId, ThreadId,
    TreeId, Version, WriteFateId,
};
use crate::intent::{MessageRegister, OverlayRecord};
use crate::plans::planned::Grant;
use crate::records::{Hue, Kind, Parent};
use crate::time::EpochMillis;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IdError {
    Tree {
        value: String,
        prefix: &'static str,
        digits: usize,
    },
    Folder {
        value: String,
        prefix: &'static str,
        digits: usize,
    },
    Step {
        value: String,
        chars: usize,
    },
    Kind {
        value: String,
        chars: usize,
    },
    Thread {
        value: String,
        length: RangeInclusive<usize>,
    },
    Message {
        value: String,
        length: RangeInclusive<usize>,
    },
    Proposal {
        value: String,
        length: RangeInclusive<usize>,
    },
    WriteFate {
        value: String,
        length: RangeInclusive<usize>,
    },
    Subtask {
        value: String,
        length: RangeInclusive<usize>,
    },
    StepLink {
        value: String,
        length: RangeInclusive<usize>,
    },
    Agent {
        value: String,
        length: RangeInclusive<usize>,
    },
    RequestEmpty,
    RequestLength {
        value: String,
        chars: usize,
    },
    RequestPartMark {
        value: String,
    },
    RequestNul {
        value: String,
    },
}

impl fmt::Display for IdError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            IdError::Tree {
                value,
                prefix,
                digits,
            } => write!(
                formatter,
                "a tree id is {prefix} and {digits} lowercase hex digits, and {value:?} is not"
            ),
            IdError::Folder {
                value,
                prefix,
                digits,
            } => write!(
                formatter,
                "a folder id is {prefix} and {digits} lowercase hex digits, and {value:?} is not"
            ),
            IdError::Step { value, chars } => write!(
                formatter,
                "a step id holds 1 to {} characters, and {value:?} holds {chars}",
                StepId::MAX_CHARS
            ),
            IdError::Kind { value, chars } => write!(
                formatter,
                "a kind id holds 1 to {} characters, and {value:?} holds {chars}",
                KindId::MAX_CHARS
            ),
            IdError::Thread { value, length } => write!(
                formatter,
                "a conversation id is {} to {} of A-Z, a-z, 0-9, _ and -, and {value:?} is not",
                length.start(),
                length.end()
            ),
            IdError::Message { value, length } => write!(
                formatter,
                "a message id is {} to {} of A-Z, a-z, 0-9, _ and -, and {value:?} is not",
                length.start(),
                length.end()
            ),
            IdError::Proposal { value, length } => write!(
                formatter,
                "a proposal id is {} to {} of A-Z, a-z, 0-9, _ and -, and {value:?} is not",
                length.start(),
                length.end()
            ),
            IdError::WriteFate { value, length } => write!(
                formatter,
                "a write fate id is {} to {} of A-Z, a-z, 0-9, _ and -, and {value:?} is not",
                length.start(),
                length.end()
            ),
            IdError::Subtask { value, length } => write!(
                formatter,
                "a subtask id is {} to {} of A-Z, a-z, 0-9, _ and -, and {value:?} is not",
                length.start(),
                length.end()
            ),
            IdError::StepLink { value, length } => write!(
                formatter,
                "a step link id is {} to {} of A-Z, a-z, 0-9, _ and -, and {value:?} is not",
                length.start(),
                length.end()
            ),
            IdError::Agent { value, length } => write!(
                formatter,
                "an agent id is {} to {} of A-Z, a-z, 0-9, _ and -, and {value:?} is not",
                length.start(),
                length.end()
            ),
            IdError::RequestEmpty => write!(
                formatter,
                "argument \"requestId\" must be a non-empty string, got \"\""
            ),
            IdError::RequestLength { chars, .. } => write!(
                formatter,
                "requestId is {chars} characters, {} over the {} cap",
                chars - RequestId::MAX_CHARS,
                RequestId::MAX_CHARS
            ),
            IdError::RequestPartMark { .. } => write!(
                formatter,
                "requestId must not contain \"{}\" — send any other id of your choosing",
                RequestId::PART_MARK
            ),
            IdError::RequestNul { .. } => write!(
                formatter,
                "requestId must not contain U+0000 — send any other id of your choosing"
            ),
        }
    }
}

impl Error for IdError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RoadmapError {
    DuplicateStep(StepId),
    DuplicateEdge { from: StepId, to: StepId },
    DuplicateKind(KindId),
    DuplicateMark(StepId),
    DuplicatePointer(StepId),
}

impl fmt::Display for RoadmapError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RoadmapError::DuplicateStep(id) => {
                write!(formatter, "two step records hold the id {:?}", id.as_str())
            }
            RoadmapError::DuplicateEdge { from, to } => write!(
                formatter,
                "two edge records link {:?} to {:?}",
                from.as_str(),
                to.as_str()
            ),
            RoadmapError::DuplicateKind(id) => {
                write!(formatter, "two kind records hold the id {:?}", id.as_str())
            }
            RoadmapError::DuplicateMark(step) => {
                write!(formatter, "two marks are on the step {:?}", step.as_str())
            }
            RoadmapError::DuplicatePointer(step) => {
                write!(
                    formatter,
                    "two pointers are on the step {:?}",
                    step.as_str()
                )
            }
        }
    }
}

impl Error for RoadmapError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AccountError {
    DuplicateTree(TreeId),
    DuplicateRoadmap(TreeId),
    RoadmapWithoutTree(TreeId),
}

impl fmt::Display for AccountError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AccountError::DuplicateTree(id) => {
                write!(formatter, "two tree records hold the id {}", id.text())
            }
            AccountError::DuplicateRoadmap(id) => {
                write!(
                    formatter,
                    "two roadmaps are read for the tree {}",
                    id.text()
                )
            }
            AccountError::RoadmapWithoutTree(id) => write!(
                formatter,
                "a roadmap is read for the tree {}, and the account holds no record of it",
                id.text()
            ),
        }
    }
}

impl Error for AccountError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FolderError {
    DuplicateFolder(FolderId),
}

impl fmt::Display for FolderError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FolderError::DuplicateFolder(id) => {
                write!(formatter, "two folder records hold the id {}", id.text())
            }
        }
    }
}

impl Error for FolderError {}

// Why a folder is not made, changed or filed in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FolderRefusal {
    NoSuchFolder(FolderId),
    NameTaken {
        name: String,
        holder: FolderId,
        holder_name: String,
    },
    Capacity {
        after: usize,
        max: usize,
    },
    // A subtree is where its root is.
    NotARoot {
        tree: TreeId,
        place: Parent,
        root: TreeId,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CoachError {
    DuplicateThread(ThreadId),
    DuplicateMessage(MessageId),
    DuplicateProposal(ProposalId),
    DuplicateWriteFate(WriteFateId),
}

impl fmt::Display for CoachError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CoachError::DuplicateThread(id) => write!(
                formatter,
                "two conversation records hold the id {:?}",
                id.as_str()
            ),
            CoachError::DuplicateMessage(id) => {
                write!(
                    formatter,
                    "two message records hold the id {:?}",
                    id.as_str()
                )
            }
            CoachError::DuplicateProposal(id) => {
                write!(
                    formatter,
                    "two proposal records hold the id {:?}",
                    id.as_str()
                )
            }
            CoachError::DuplicateWriteFate(id) => write!(
                formatter,
                "two write fate records hold the id {:?}",
                id.as_str()
            ),
        }
    }
}

impl Error for CoachError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ActivityError {
    OtherTree {
        tree: TreeId,
        later: TreeId,
    },
    OtherGesture {
        gesture: Option<GestureId>,
        later: Option<GestureId>,
    },
    OtherAgent {
        tree: TreeId,
    },
}

impl fmt::Display for ActivityError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ActivityError::OtherTree { tree, later } => write!(
                formatter,
                "an activity row of {} folds no intent of {}",
                tree.text(),
                later.text()
            ),
            ActivityError::OtherGesture { gesture, later } => {
                let named = |gesture: &Option<GestureId>| match gesture {
                    Some(gesture) => format!("the gesture {:?}", gesture.as_str()),
                    None => "no gesture".to_owned(),
                };
                write!(
                    formatter,
                    "an activity row folds only later intents of its own gesture, and it holds {} where the later intent holds {}",
                    named(gesture),
                    named(later)
                )
            }
            ActivityError::OtherAgent { tree } => write!(
                formatter,
                "an activity row of {} folds only what the same agent did, or the person as they did themselves",
                tree.text()
            ),
        }
    }
}

impl Error for ActivityError {}

// A row saved or deleted at the version it was loaded at. An agent's id and a step's are a person's words, so left out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VersionedRow {
    Refresh(TreeId),
    Agent,
    Assignment(TreeId),
}

impl fmt::Display for VersionedRow {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            VersionedRow::Refresh(tree) => write!(formatter, "the refresh of {}", tree.text()),
            VersionedRow::Agent => write!(formatter, "the agent"),
            VersionedRow::Assignment(tree) => {
                write!(formatter, "the hold of a step in {}", tree.text())
            }
        }
    }
}

// A write that met another version, or a row not loaded that has no place now, so the action runs again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OptimisticLockingError {
    row: VersionedRow,
    loaded: Option<Version>,
}

impl OptimisticLockingError {
    pub fn new(row: VersionedRow, loaded: Option<Version>) -> OptimisticLockingError {
        OptimisticLockingError { row, loaded }
    }
}

impl fmt::Display for OptimisticLockingError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let row = &self.row;
        match self.loaded {
            Some(loaded) => write!(
                formatter,
                "{row} was loaded at version {}, and another write has moved it since",
                loaded.value()
            ),
            None => write!(
                formatter,
                "{row} was new when it was made, and another write has taken its place since"
            ),
        }
    }
}

impl Error for OptimisticLockingError {}

// Why a batch was not written: a versioned entity moved since it was loaded, or the store failed.
#[derive(Debug, PartialEq)]
pub enum BatchError<F> {
    Conflict(OptimisticLockingError),
    Fault(F),
}

impl<F: fmt::Display> fmt::Display for BatchError<F> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BatchError::Conflict(conflict) => write!(formatter, "{conflict}"),
            BatchError::Fault(fault) => write!(formatter, "{fault}"),
        }
    }
}

impl<F: fmt::Debug + fmt::Display> Error for BatchError<F> {}

// Why an agent serves nothing: too few or too many kinds are named, or a name is none a kind can have.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ServedKindsError {
    Count { most: usize },
    Name { index: usize, error: TextError },
}

impl fmt::Display for ServedKindsError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ServedKindsError::Count { most } => {
                write!(formatter, "an agent serves 1 to {most} kinds")
            }
            ServedKindsError::Name { index, error } => {
                write!(formatter, "the name of kind {index} {error}")
            }
        }
    }
}

impl Error for ServedKindsError {}

// Why an agent's request is refused: its folder is gone, or its account has every agent it may, each asking of late.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AgentRefusal {
    FolderGone { folder: FolderId },
    Full { most: usize, wait_millis: u64 },
}

impl fmt::Display for AgentRefusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AgentRefusal::FolderGone { folder } => {
                write!(formatter, "the account holds no folder {}", folder.text())
            }
            AgentRefusal::Full { most, wait_millis } => write!(
                formatter,
                "the account has {most} agents, and the longest silent keeps its place for {wait_millis} ms more"
            ),
        }
    }
}

impl Error for AgentRefusal {}

// Why a listing's refresh cannot be claimed: it is fresh, or another worker holds it until its claim lapses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RefreshError {
    Fresh { tree: TreeId },
    Held { tree: TreeId, until: EpochMillis },
}

impl fmt::Display for RefreshError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RefreshError::Fresh { tree } => write!(
                formatter,
                "the listing of {} is fresh, so there is nothing to claim",
                tree.text()
            ),
            RefreshError::Held { tree, until } => write!(
                formatter,
                "the listing of {} is claimed until {} ms",
                tree.text(),
                until.millis()
            ),
        }
    }
}

impl Error for RefreshError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RootWrite {
    Deletion,
    Folder,
    Visibility,
    Fork,
}

impl RootWrite {
    pub fn sentence(self) -> &'static str {
        match self {
            RootWrite::Deletion => "is deleted by a person",
            RootWrite::Folder => "takes a folder",
            RootWrite::Visibility => "has a visibility",
            RootWrite::Fork => "is forked",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnconfirmedBranch {
    step: StepId,
    subtree: TreeId,
}

impl UnconfirmedBranch {
    pub fn new(step: StepId, subtree: TreeId) -> UnconfirmedBranch {
        UnconfirmedBranch { step, subtree }
    }

    pub fn step(&self) -> &StepId {
        &self.step
    }

    pub fn subtree(&self) -> TreeId {
        self.subtree
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    NotARoot {
        tree: TreeId,
        place: Parent,
        root: TreeId,
        write: RootWrite,
    },
    DepthLimit {
        holder: TreeId,
        depth: usize,
        limit: usize,
    },
    StepOpensATree {
        tree: TreeId,
        step: StepId,
        opens: TreeId,
    },
    Forbidden {
        tree: TreeId,
        record: OverlayRecord,
        owner: AccountId,
        writer: AccountId,
    },
    TurnFinal {
        message: MessageId,
        state: MessageState,
        register: MessageRegister,
    },
}

impl Refusal {
    pub fn code(&self) -> &'static str {
        match self {
            Refusal::NotARoot { .. } => "not-a-root",
            Refusal::DepthLimit { .. } => "depth-limit",
            Refusal::StepOpensATree { .. } => "step-opens-a-tree",
            Refusal::Forbidden { .. } => "forbidden",
            Refusal::TurnFinal { .. } => "turn-final",
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::NotARoot {
                tree,
                place,
                root,
                write,
            } => write!(
                formatter,
                "{} hangs from the step {:?} of {} under the root {}, and only a root {}",
                tree.text(),
                place.step().as_str(),
                place.tree().text(),
                root.text(),
                write.sentence()
            ),
            Refusal::DepthLimit {
                holder,
                depth,
                limit,
            } => write!(
                formatter,
                "a subtree under {} would sit {depth} deep, and none sits deeper than {limit}",
                holder.text()
            ),
            Refusal::StepOpensATree { tree, step, opens } => write!(
                formatter,
                "the step {:?} of {} opens {}, so it takes no subtree",
                step.as_str(),
                tree.text(),
                opens.text()
            ),
            Refusal::Forbidden {
                tree,
                record,
                owner,
                writer,
            } => write!(
                formatter,
                "a {} on {} is written by its owner {:?} alone, and {:?} is a reader of it",
                record.noun(),
                tree.text(),
                owner.as_str(),
                writer.as_str()
            ),
            Refusal::TurnFinal {
                message,
                state,
                register,
            } => write!(
                formatter,
                "the message {:?} ended its turn {}, so its {} is final",
                message.as_str(),
                state.name(),
                register.noun()
            ),
        }
    }
}

impl Error for Refusal {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlanRefusal {
    Rule(Refusal),
    StepGone {
        tree: TreeId,
        step: StepId,
    },
    BranchUnconfirmed {
        tree: TreeId,
        unconfirmed: Vec<UnconfirmedBranch>,
    },
    OwnsASubtree {
        tree: TreeId,
        step: StepId,
        subtree: TreeId,
        opens: Option<TreeId>,
    },
    OpensATree {
        tree: TreeId,
        step: StepId,
        opens: TreeId,
    },
    ShowsOwnersProgress {
        tree: TreeId,
        step: StepId,
        subtree: TreeId,
    },
}

impl PlanRefusal {
    pub fn code(&self) -> &'static str {
        match self {
            PlanRefusal::Rule(refusal) => refusal.code(),
            PlanRefusal::StepGone { .. } => "step-gone",
            PlanRefusal::BranchUnconfirmed { .. } => "branch-unconfirmed",
            PlanRefusal::OwnsASubtree { .. } => "owns-a-subtree",
            PlanRefusal::OpensATree { .. } | PlanRefusal::ShowsOwnersProgress { .. } => {
                "opens-a-tree"
            }
        }
    }
}

impl From<Refusal> for PlanRefusal {
    fn from(refusal: Refusal) -> Self {
        PlanRefusal::Rule(refusal)
    }
}

impl fmt::Display for PlanRefusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PlanRefusal::Rule(refusal) => refusal.fmt(formatter),
            PlanRefusal::StepGone { tree, step } => write!(
                formatter,
                "{} holds no present step {:?}",
                tree.text(),
                step.as_str()
            ),
            PlanRefusal::BranchUnconfirmed { tree, unconfirmed } => {
                let owned: Vec<String> = unconfirmed
                    .iter()
                    .map(|branch| {
                        format!(
                            "{:?} owns {}",
                            branch.step().as_str(),
                            branch.subtree().text()
                        )
                    })
                    .collect();
                write!(
                    formatter,
                    "a delete of steps of {} does not name the subtrees these steps own: {}",
                    tree.text(),
                    owned.join(", ")
                )
            }
            PlanRefusal::OwnsASubtree {
                tree,
                step,
                subtree,
                opens: Some(opens),
            } => write!(
                formatter,
                "the step {:?} of {} owns the subtree {}, so its pointer takes no {}",
                step.as_str(),
                tree.text(),
                subtree.text(),
                opens.text()
            ),
            PlanRefusal::OwnsASubtree {
                tree,
                step,
                subtree,
                opens: None,
            } => write!(
                formatter,
                "the step {:?} of {} owns the subtree {}, so its pointer is not cleared",
                step.as_str(),
                tree.text(),
                subtree.text()
            ),
            PlanRefusal::OpensATree { tree, step, opens } => write!(
                formatter,
                "the step {:?} of {} opens {}: it is complete when that roadmap is, and takes no mark",
                step.as_str(),
                tree.text(),
                opens.text()
            ),
            PlanRefusal::ShowsOwnersProgress {
                tree,
                step,
                subtree,
            } => write!(
                formatter,
                "the step {:?} of {} owns the subtree {}: it shows its owner's progress on that subtree and takes no mark of its own",
                step.as_str(),
                tree.text(),
                subtree.text()
            ),
        }
    }
}

impl Error for PlanRefusal {}

impl From<PlanRefusal> for PlanError {
    fn from(refusal: PlanRefusal) -> Self {
        PlanError::Refused(refusal)
    }
}

impl From<Refusal> for PlanError {
    fn from(refusal: Refusal) -> Self {
        PlanError::Refused(PlanRefusal::Rule(refusal))
    }
}

impl From<FolderRefusal> for PlanError {
    fn from(refusal: FolderRefusal) -> Self {
        match refusal {
            FolderRefusal::NoSuchFolder(folder) => PlanError::NoSuchFolder { folder },
            FolderRefusal::NameTaken {
                name,
                holder,
                holder_name,
            } => PlanError::FolderNameTaken {
                name,
                holder,
                holder_name,
            },
            FolderRefusal::Capacity { after, max } => PlanError::FolderCapacity { after, max },
            FolderRefusal::NotARoot { tree, place, root } => PlanError::from(Refusal::NotARoot {
                tree,
                place,
                root,
                write: RootWrite::Folder,
            }),
        }
    }
}

// Why a roadmap command answers no change: a rule's refusal, or one of the engine's codes the command decides.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandRefusal {
    Rule(Refusal),
    UnknownStep {
        tree: TreeId,
        step: StepId,
    },
    UnknownKind {
        tree: TreeId,
        kind: KindId,
    },
    RootMismatch {
        tree: TreeId,
        named: TreeId,
        root: TreeId,
    },
    TreeIdTaken {
        tree: TreeId,
    },
    UncreatedTree {
        tree: TreeId,
    },
    SubtreeMisplaced {
        subtree: TreeId,
        named: Parent,
        place: Option<Parent>,
    },
}

impl From<Refusal> for CommandRefusal {
    fn from(refusal: Refusal) -> Self {
        CommandRefusal::Rule(refusal)
    }
}

impl fmt::Display for CommandRefusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CommandRefusal::Rule(refusal) => refusal.fmt(formatter),
            CommandRefusal::UnknownStep { tree, step } => write!(
                formatter,
                "{} holds no step {:?}, alive or dead",
                tree.text(),
                step.as_str()
            ),
            CommandRefusal::UnknownKind { tree, kind } => write!(
                formatter,
                "{} holds no kind {:?}, alive or dead",
                tree.text(),
                kind.as_str()
            ),
            CommandRefusal::RootMismatch { tree, named, root } => write!(
                formatter,
                "{} sits under the root {}, not the {} the call names",
                tree.text(),
                root.text(),
                named.text()
            ),
            CommandRefusal::TreeIdTaken { tree } => {
                write!(formatter, "the tree id {} is taken", tree.text())
            }
            CommandRefusal::UncreatedTree { tree } => {
                write!(
                    formatter,
                    "the account holds no tree record {}",
                    tree.text()
                )
            }
            CommandRefusal::SubtreeMisplaced {
                subtree,
                named,
                place: Some(place),
            } => write!(
                formatter,
                "{} hangs from the step {:?} of {}, not the step {:?} of {} the call names",
                subtree.text(),
                place.step().as_str(),
                place.tree().text(),
                named.step().as_str(),
                named.tree().text()
            ),
            CommandRefusal::SubtreeMisplaced {
                subtree,
                named,
                place: None,
            } => write!(
                formatter,
                "{} is a root, not the subtree of the step {:?} of {} the call names",
                subtree.text(),
                named.step().as_str(),
                named.tree().text()
            ),
        }
    }
}

impl Error for CommandRefusal {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextError {
    Nul,
    TooLong { chars: usize, max_chars: usize },
    Blank,
}

impl fmt::Display for TextError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TextError::Nul => write!(formatter, "holds a NUL character"),
            TextError::Blank => write!(formatter, "holds nothing but white space"),
            TextError::TooLong { chars, max_chars } => write!(
                formatter,
                "is {chars} characters, {} over the {max_chars} cap",
                chars - max_chars
            ),
        }
    }
}

impl Error for TextError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinksError {
    TooMany { links: usize, max_links: usize },
    Url { index: usize, error: TextError },
    Label { index: usize, error: TextError },
    NotShown { index: usize },
    Repeated { index: usize, first: usize },
}

impl fmt::Display for LinksError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LinksError::TooMany { links, max_links } => write!(
                formatter,
                "the links would hold {links} links, {} over the {max_links} cap",
                links - max_links
            ),
            LinksError::Url { index, error } => {
                write!(formatter, "the url of link {index} {error}")
            }
            LinksError::Label { index, error } => {
                write!(formatter, "the label of link {index} {error}")
            }
            LinksError::NotShown { index } => write!(
                formatter,
                "the url of link {index} starts with none of http:, https: and mailto:"
            ),
            LinksError::Repeated { index, first } => {
                write!(formatter, "link {index} repeats the url of link {first}")
            }
        }
    }
}

impl Error for LinksError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Capacity {
    Steps,
    Edges,
    Kinds,
}

impl Capacity {
    pub fn noun(self) -> &'static str {
        match self {
            Capacity::Steps => "steps",
            Capacity::Edges => "edges",
            Capacity::Kinds => "kinds",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowList {
    Updates,
    EdgeChanges,
    Deletions,
    Nodes,
    Marks,
    Tombstones,
    Branches,
    Kinds,
    FolderRows,
}

impl RowList {
    pub fn noun(self) -> &'static str {
        match self {
            RowList::Updates => "updates",
            RowList::EdgeChanges => "edge changes",
            RowList::Deletions => "steps to delete",
            RowList::Nodes => "nodes",
            RowList::Marks => "marks",
            RowList::Tombstones => "tombstones",
            RowList::Branches => "branches",
            RowList::Kinds => "kinds",
            RowList::FolderRows => "folder rows",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EdgeList {
    Add,
    Remove,
}

impl EdgeList {
    pub fn name(self) -> &'static str {
        match self {
            EdgeList::Add => "add",
            EdgeList::Remove => "remove",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinksMode {
    Replace,
    Add,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unnamed {
    row: Option<usize>,
    step: Option<StepId>,
}

impl Unnamed {
    pub fn new(row: Option<usize>, step: Option<StepId>) -> Unnamed {
        Unnamed { row, step }
    }

    pub fn row(&self) -> Option<usize> {
        self.row
    }

    pub fn step(&self) -> Option<&StepId> {
        self.step.as_ref()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlanError {
    NoSuchTree {
        tree: TreeId,
    },
    Forbidden {
        tree: TreeId,
        owner: AccountId,
        writer: AccountId,
    },
    NotGranted {
        grant: Grant,
    },
    Refused(PlanRefusal),
    EmptyLegend,
    RowCount {
        list: RowList,
        rows: usize,
        max_rows: usize,
    },
    RepeatedStep {
        list: RowList,
        row: usize,
        step: StepId,
        first_row: usize,
    },
    RepeatedKind {
        row: usize,
        kind: KindId,
        first_row: usize,
    },
    RepeatedEdge {
        from: StepId,
        to: StepId,
        first: EdgeList,
        again: EdgeList,
    },
    RowSetsNothing {
        row: usize,
        step: StepId,
    },
    NoLinksAdded {
        row: usize,
    },
    OutOfOrderUnmarked {
        step: StepId,
    },
    TombstoneAlsoSent {
        steps: Vec<StepId>,
    },
    TombstonePrerequisite {
        row: usize,
        step: StepId,
    },
    UnknownSteps {
        tree: TreeId,
        steps: Vec<StepId>,
    },
    UnknownKind {
        row: Option<usize>,
        kind: KindId,
        legend: Vec<KindId>,
    },
    HueMismatch {
        row: Option<usize>,
        kind: KindId,
        hue: Hue,
        color: Hue,
    },
    UnnamedHue {
        steps: Vec<Unnamed>,
        legend: Vec<Kind>,
        legend_of_the_batch: bool,
    },
    Links {
        row: Option<usize>,
        mode: LinksMode,
        error: LinksError,
    },
    Description {
        row: usize,
        error: TextError,
    },
    OpensNotYours {
        row: Option<usize>,
        opens: TreeId,
    },
    OverCapacity {
        tree: TreeId,
        capacity: Capacity,
        after: usize,
        max: usize,
    },
    KindExists {
        kind: KindId,
    },
    NoSuchKind {
        kind: KindId,
    },
    HueTaken {
        row: Option<usize>,
        hue: Hue,
        owner: KindId,
    },
    KindInUse {
        kind: KindId,
        hue: Hue,
        steps: usize,
    },
    NothingToSet {
        kind: KindId,
    },
    TreeIdTaken {
        tree: TreeId,
    },
    TreeEditEmpty,
    BlankTitle,
    NoSuchFolder {
        folder: FolderId,
    },
    FolderIdTaken {
        folder: FolderId,
    },
    FolderNameTaken {
        name: String,
        holder: FolderId,
        holder_name: String,
    },
    FolderCapacity {
        after: usize,
        max: usize,
    },
    FolderRowSetsNothing {
        row: usize,
        folder: FolderId,
    },
    NotInFolder {
        tree: TreeId,
        folder: FolderId,
    },
}

impl fmt::Display for PlanError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PlanError::NoSuchTree { tree } => {
                write!(formatter, "the caller reads no tree {}", tree.text())
            }
            PlanError::Forbidden {
                tree,
                owner,
                writer,
            } => write!(
                formatter,
                "{} belongs to {}, and {} writes only its own trees",
                tree.text(),
                owner.as_str(),
                writer.as_str()
            ),
            PlanError::NotGranted { grant } => {
                write!(formatter, "the connection holds no {} grant", grant.name())
            }
            PlanError::Refused(refusal) => write!(formatter, "{refusal}"),
            PlanError::EmptyLegend => formatter.write_str("a sent legend names no kind"),
            PlanError::RowCount {
                list,
                rows: 0,
                max_rows,
            } => write!(
                formatter,
                "the {} hold no row, and hold 1 to {max_rows}",
                list.noun()
            ),
            PlanError::RowCount {
                list,
                rows,
                max_rows,
            } => write!(
                formatter,
                "the {} hold {rows} rows, and hold at most {max_rows}",
                list.noun()
            ),
            PlanError::RepeatedStep {
                list,
                row,
                step,
                first_row,
            } => write!(
                formatter,
                "row {row} of the {} names the step {:?} that row {first_row} names",
                list.noun(),
                step.as_str()
            ),
            PlanError::RepeatedKind {
                row,
                kind,
                first_row,
            } => write!(
                formatter,
                "row {row} names the kind {:?} that row {first_row} names",
                kind.as_str()
            ),
            PlanError::RepeatedEdge {
                from,
                to,
                first,
                again,
            } if first == again => write!(
                formatter,
                "the {} list names the edge {:?} -> {:?} twice",
                again.name(),
                from.as_str(),
                to.as_str()
            ),
            PlanError::RepeatedEdge {
                from,
                to,
                first,
                again,
            } => write!(
                formatter,
                "the {} list names the edge {:?} -> {:?} that the {} list names",
                again.name(),
                from.as_str(),
                to.as_str(),
                first.name()
            ),
            PlanError::RowSetsNothing { row, step } => write!(
                formatter,
                "row {row} sets nothing on the step {:?}",
                step.as_str()
            ),
            PlanError::NoLinksAdded { row } => write!(formatter, "row {row} adds no link"),
            PlanError::OutOfOrderUnmarked { step } => write!(
                formatter,
                "the mark on {:?} is out of order but not complete",
                step.as_str()
            ),
            PlanError::TombstoneAlsoSent { steps } => write!(
                formatter,
                "the graft both sends and tombstones {:?}",
                steps.iter().map(StepId::as_str).collect::<Vec<_>>()
            ),
            PlanError::TombstonePrerequisite { row, step } => write!(
                formatter,
                "node {row} follows {:?}, which the graft tombstones",
                step.as_str()
            ),
            PlanError::UnknownSteps { tree, steps } => write!(
                formatter,
                "{} holds no present step {:?}",
                tree.text(),
                steps.iter().map(StepId::as_str).collect::<Vec<_>>()
            ),
            PlanError::UnknownKind { kind, legend, .. } => write!(
                formatter,
                "the kind {:?} is not in the legend {:?}",
                kind.as_str(),
                legend.iter().map(KindId::as_str).collect::<Vec<_>>()
            ),
            PlanError::HueMismatch {
                kind, hue, color, ..
            } => write!(
                formatter,
                "the kind {:?} wears {}, and the color sent is {}",
                kind.as_str(),
                hue.name(),
                color.name()
            ),
            PlanError::UnnamedHue { steps, legend, .. } => write!(
                formatter,
                "{} new steps name no kind nor color, and none of the {} kinds wears {}",
                steps.len(),
                legend.len(),
                Hue::UNNAMED.name()
            ),
            PlanError::Links { error, .. } => write!(formatter, "{error}"),
            PlanError::Description { row, error } => {
                write!(formatter, "the description row {row} leaves {error}")
            }
            PlanError::OpensNotYours { opens, .. } => write!(
                formatter,
                "{} is no standing tree of the caller's",
                opens.text()
            ),
            PlanError::OverCapacity {
                tree,
                capacity,
                after,
                max,
            } => write!(
                formatter,
                "{} would hold {after} {}, and holds at most {max}",
                tree.text(),
                capacity.noun()
            ),
            PlanError::KindExists { kind } => {
                write!(
                    formatter,
                    "the legend holds the kind {:?} already",
                    kind.as_str()
                )
            }
            PlanError::NoSuchKind { kind } => {
                write!(formatter, "the legend holds no kind {:?}", kind.as_str())
            }
            PlanError::HueTaken { hue, owner, .. } => write!(
                formatter,
                "the hue {} belongs to the kind {:?}",
                hue.name(),
                owner.as_str()
            ),
            PlanError::KindInUse { kind, hue, steps } => write!(
                formatter,
                "the kind {:?} is worn by {steps} steps in {}",
                kind.as_str(),
                hue.name()
            ),
            PlanError::NothingToSet { kind } => {
                write!(
                    formatter,
                    "the edit of the kind {:?} sets nothing",
                    kind.as_str()
                )
            }
            PlanError::TreeIdTaken { tree } => {
                write!(formatter, "the tree id {} is taken", tree.text())
            }
            PlanError::TreeEditEmpty => write!(
                formatter,
                "the tree edit sets none of the title, the guide and the folder"
            ),
            PlanError::BlankTitle => write!(formatter, "the title holds nothing but white space"),
            PlanError::NoSuchFolder { folder } => {
                write!(formatter, "the account holds no folder {}", folder.text())
            }
            PlanError::FolderIdTaken { folder } => {
                write!(
                    formatter,
                    "the account holds the folder {} already",
                    folder.text()
                )
            }
            PlanError::FolderNameTaken {
                name,
                holder,
                holder_name,
            } => write!(
                formatter,
                "{name:?} collides with the folder {} named {holder_name:?}",
                holder.text()
            ),
            PlanError::FolderCapacity { after, max } => write!(
                formatter,
                "the account would hold {after} folders, and holds at most {max}"
            ),
            PlanError::FolderRowSetsNothing { row, folder } => write!(
                formatter,
                "row {row} sets nothing on the folder {}",
                folder.text()
            ),
            PlanError::NotInFolder { tree, folder } => write!(
                formatter,
                "{} is no roadmap of the folder {}",
                tree.text(),
                folder.text()
            ),
        }
    }
}

impl Error for PlanError {}

// Where a copy's tree id came from: the request asked for it, or the fork derived it from its request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopyId {
    Asked,
    Derived,
}

// Why a fork stands nowhere: refused before its first write, or a cut fork's moved source or deleted copy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ForkError {
    NotGranted,
    NoSuchTree {
        tree: TreeId,
    },
    NotARoot {
        tree: TreeId,
        place: Parent,
        root: TreeId,
    },
    TreeIdTaken {
        tree: TreeId,
        id: CopyId,
    },
    OverCapacity {
        source: TreeId,
        capacity: Capacity,
        count: usize,
        max: usize,
    },
    SourceMoved {
        tree: TreeId,
    },
    CopyGone {
        tree: TreeId,
    },
}

impl fmt::Display for ForkError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ForkError::NotGranted => write!(
                formatter,
                "a fork writes a copy, and the caller holds no write grant: connect with roadmap:write"
            ),
            ForkError::NoSuchTree { tree } => write!(
                formatter,
                "the caller reads no roadmap {}: fork a public roadmap or one of the caller's own",
                tree.text()
            ),
            ForkError::NotARoot { tree, place, root } => write!(
                formatter,
                "{} hangs from step {} of {}: fork its root {}, which copies it too",
                tree.text(),
                place.step().as_str(),
                place.tree().text(),
                root.text()
            ),
            ForkError::TreeIdTaken {
                tree,
                id: CopyId::Asked,
            } => write!(
                formatter,
                "the copy's tree id {} is taken: ask for another id, or for none",
                tree.text()
            ),
            ForkError::TreeIdTaken {
                tree,
                id: CopyId::Derived,
            } => write!(
                formatter,
                "the copy's tree id {} is taken: send the fork under a new request id",
                tree.text()
            ),
            ForkError::OverCapacity {
                source,
                capacity,
                count,
                max,
            } => write!(
                formatter,
                "{} holds {count} {}, past the {max} a copy may hold: fork a roadmap within it",
                source.text(),
                capacity.noun()
            ),
            ForkError::SourceMoved { tree } => write!(
                formatter,
                "{} changed while the fork was cut short, so its copies were removed: fork again under a new request id",
                tree.text()
            ),
            ForkError::CopyGone { tree } => write!(
                formatter,
                "the copy {}, or one beneath it, was deleted before the fork landed: fork again under a new request id",
                tree.text()
            ),
        }
    }
}

impl Error for ForkError {}

// Why a read's query asks for nothing it can answer: a limit out of its range, a seq not a number, an unknown cursor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AskError {
    Limit { got: String, most: usize },
    Since { got: String },
    Cursor { got: String },
}

impl fmt::Display for AskError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AskError::Limit { got, most } => {
                write!(
                    formatter,
                    "limit must be a number between 1 and {most}; got {got}"
                )
            }
            AskError::Since { got } => write!(
                formatter,
                "since must be the seq of an event already read, 0 or more; got {got}"
            ),
            AskError::Cursor { got } => write!(
                formatter,
                "cursor must be a gallery page's nextCursor, sent back as it came; got {got}"
            ),
        }
    }
}

impl Error for AskError {}

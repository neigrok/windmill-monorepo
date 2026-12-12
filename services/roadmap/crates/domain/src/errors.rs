use std::error::Error;
use std::fmt;
use std::ops::RangeInclusive;

use crate::coach::MessageState;
use crate::ids::{
    AccountId, FolderId, GestureId, KindId, MessageId, ProposalId, StepId, ThreadId, TreeId,
    WriteFateId,
};
use crate::intent::{MessageRegister, OverlayRecord};
use crate::records::Parent;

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
        }
    }
}

impl Error for ActivityError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RootWrite {
    Deletion,
    Folder,
    Visibility,
}

impl RootWrite {
    pub fn sentence(self) -> &'static str {
        match self {
            RootWrite::Deletion => "is deleted by a person",
            RootWrite::Folder => "takes a folder",
            RootWrite::Visibility => "has a visibility",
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
            Refusal::StepGone { .. } => "step-gone",
            Refusal::BranchUnconfirmed { .. } => "branch-unconfirmed",
            Refusal::OwnsASubtree { .. } => "owns-a-subtree",
            Refusal::OpensATree { .. } | Refusal::ShowsOwnersProgress { .. } => "opens-a-tree",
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
            Refusal::StepGone { tree, step } => write!(
                formatter,
                "{} holds no present step {:?}",
                tree.text(),
                step.as_str()
            ),
            Refusal::BranchUnconfirmed { tree, unconfirmed } => {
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
            Refusal::OwnsASubtree {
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
            Refusal::OwnsASubtree {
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
            Refusal::OpensATree { tree, step, opens } => write!(
                formatter,
                "the step {:?} of {} opens {}: it is complete when that roadmap is, and takes no mark",
                step.as_str(),
                tree.text(),
                opens.text()
            ),
            Refusal::ShowsOwnersProgress {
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
                register.name()
            ),
        }
    }
}

impl Error for Refusal {}

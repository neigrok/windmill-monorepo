use crate::ids::{FolderId, KindId, StepId};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Replica,
    Server,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TreeWrite {
    Death,
    Folder(Option<FolderId>),
}

impl TreeWrite {
    pub fn files(self) -> bool {
        match self {
            TreeWrite::Folder(Some(_)) => true,
            TreeWrite::Folder(None) | TreeWrite::Death => false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WrittenLife {
    Alive,
    Dead,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RoadmapWrite {
    Step {
        step: StepId,
        life: Option<WrittenLife>,
    },
    Kind {
        kind: KindId,
        life: Option<WrittenLife>,
    },
}

impl RoadmapWrite {
    pub fn life(&self) -> Option<WrittenLife> {
        match self {
            RoadmapWrite::Step { life, .. } | RoadmapWrite::Kind { life, .. } => *life,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MetaRegister {
    Title,
    Guide,
    GuideInherited,
    Visibility,
    Reach,
    Root,
    Parent,
    Depth,
    ForkedFrom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverlayRecord {
    Progress,
    Pointer,
    Subtask,
    StepLink,
    StepNote,
}

impl OverlayRecord {
    pub fn owners_only() -> [OverlayRecord; 4] {
        [
            OverlayRecord::Pointer,
            OverlayRecord::Subtask,
            OverlayRecord::StepLink,
            OverlayRecord::StepNote,
        ]
    }

    pub fn noun(self) -> &'static str {
        match self {
            OverlayRecord::Progress => "mark",
            OverlayRecord::Pointer => "pointer",
            OverlayRecord::Subtask => "subtask",
            OverlayRecord::StepLink => "step link",
            OverlayRecord::StepNote => "step note",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageRegister {
    ThreadId,
    Role,
    Replica,
    Text,
    State,
    Truncated,
    Refusal,
    Calls,
    Receipts,
    ProposalId,
    Pictures,
    At,
}

impl MessageRegister {
    pub fn final_once_the_turn_ended() -> [MessageRegister; 4] {
        [
            MessageRegister::State,
            MessageRegister::Text,
            MessageRegister::Calls,
            MessageRegister::Receipts,
        ]
    }

    pub fn name(self) -> &'static str {
        match self {
            MessageRegister::ThreadId => "threadId",
            MessageRegister::Role => "role",
            MessageRegister::Replica => "replica",
            MessageRegister::Text => "text",
            MessageRegister::State => "state",
            MessageRegister::Truncated => "truncated",
            MessageRegister::Refusal => "refusal",
            MessageRegister::Calls => "calls",
            MessageRegister::Receipts => "receipts",
            MessageRegister::ProposalId => "proposalId",
            MessageRegister::Pictures => "pictures",
            MessageRegister::At => "at",
        }
    }
}

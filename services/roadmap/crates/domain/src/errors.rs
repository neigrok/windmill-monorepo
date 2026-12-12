use std::error::Error;
use std::fmt;

use crate::ids::{KindId, StepId, TreeId};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IdError {
    Tree(String),
    Step { value: String, chars: usize },
    Kind { value: String, chars: usize },
}

impl fmt::Display for IdError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            IdError::Tree(value) => write!(
                formatter,
                "a tree id is t_ and 16 lowercase hex digits, and {value:?} is not"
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

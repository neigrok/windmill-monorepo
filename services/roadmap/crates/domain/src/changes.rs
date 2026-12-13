use std::collections::BTreeSet;

use crate::ids::{KindId, MessageId, ProposalId, StepId, ThreadId, TreeId, WriteFateId};
use crate::records::Visibility;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Change {
    ReachWritten { tree: TreeId, reach: Visibility },
    GuideOwned { tree: TreeId },
    StepRevived { tree: TreeId, step: StepId },
    KindRevived { tree: TreeId, kind: KindId },
    StepEnded { tree: TreeId, step: StepId },
    SubtreeEnded { tree: TreeId },
    ThreadEnded { thread: ThreadId },
    MessageEnded { message: MessageId },
    ProposalEnded { proposal: ProposalId },
    WriteFateEnded { write_fate: WriteFateId },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Changes {
    changes: Vec<Change>,
    said: BTreeSet<Change>,
}

impl Changes {
    pub fn new(changes: Vec<Change>) -> Changes {
        let mut said = Changes::default();
        for change in changes {
            said.add(change);
        }

        said
    }

    pub fn add(&mut self, change: Change) {
        if self.said.insert(change.clone()) {
            self.changes.push(change);
        }
    }

    pub fn merge(mut self, later: Changes) -> Changes {
        for change in later.changes {
            self.add(change);
        }

        self
    }

    pub fn changes(&self) -> &[Change] {
        &self.changes
    }

    pub fn is_empty(&self) -> bool {
        self.changes.is_empty()
    }
}

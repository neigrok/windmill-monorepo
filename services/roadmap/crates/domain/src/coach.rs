use std::collections::BTreeMap;

use crate::errors::CoachError;
use crate::ids::{MessageId, ProposalId, ThreadId, TreeId, WriteFateId};
use crate::records::Life;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageState {
    Running,
    Interrupted,
    Completed,
    Declined,
    Failed,
    Stopped,
}

impl MessageState {
    pub fn turn_ended() -> [MessageState; 4] {
        [
            MessageState::Completed,
            MessageState::Declined,
            MessageState::Failed,
            MessageState::Stopped,
        ]
    }

    pub fn name(self) -> &'static str {
        match self {
            MessageState::Running => "running",
            MessageState::Interrupted => "interrupted",
            MessageState::Completed => "completed",
            MessageState::Declined => "declined",
            MessageState::Failed => "failed",
            MessageState::Stopped => "stopped",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoachThread {
    id: ThreadId,
    present: bool,
    tree: Option<TreeId>,
}

impl CoachThread {
    pub fn new(id: ThreadId, tree: Option<TreeId>) -> CoachThread {
        CoachThread {
            id,
            present: true,
            tree,
        }
    }

    pub fn with_present(self, present: bool) -> CoachThread {
        CoachThread { present, ..self }
    }

    pub fn id(&self) -> &ThreadId {
        &self.id
    }

    pub fn tree(&self) -> Option<TreeId> {
        self.tree
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoachMessage {
    id: MessageId,
    present: bool,
    thread: ThreadId,
    state: MessageState,
}

impl CoachMessage {
    pub fn new(id: MessageId, thread: ThreadId, state: MessageState) -> CoachMessage {
        CoachMessage {
            id,
            present: true,
            thread,
            state,
        }
    }

    pub fn with_present(self, present: bool) -> CoachMessage {
        CoachMessage { present, ..self }
    }

    pub fn id(&self) -> &MessageId {
        &self.id
    }

    pub fn thread(&self) -> &ThreadId {
        &self.thread
    }

    pub fn state(&self) -> MessageState {
        self.state
    }

    pub fn turn_ended(&self) -> bool {
        MessageState::turn_ended().contains(&self.state)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoachProposal {
    id: ProposalId,
    present: bool,
    thread: ThreadId,
    tree: TreeId,
}

impl CoachProposal {
    pub fn new(id: ProposalId, thread: ThreadId, tree: TreeId) -> CoachProposal {
        CoachProposal {
            id,
            present: true,
            thread,
            tree,
        }
    }

    pub fn with_present(self, present: bool) -> CoachProposal {
        CoachProposal { present, ..self }
    }

    pub fn id(&self) -> &ProposalId {
        &self.id
    }

    pub fn thread(&self) -> &ThreadId {
        &self.thread
    }

    pub fn tree(&self) -> TreeId {
        self.tree
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoachWriteFate {
    id: WriteFateId,
    present: bool,
    message: MessageId,
}

impl CoachWriteFate {
    pub fn new(id: WriteFateId, message: MessageId) -> CoachWriteFate {
        CoachWriteFate {
            id,
            present: true,
            message,
        }
    }

    pub fn with_present(self, present: bool) -> CoachWriteFate {
        CoachWriteFate { present, ..self }
    }

    pub fn id(&self) -> &WriteFateId {
        &self.id
    }

    pub fn message(&self) -> &MessageId {
        &self.message
    }
}

impl Life for CoachThread {
    fn present(&self) -> bool {
        self.present
    }
}

impl Life for CoachMessage {
    fn present(&self) -> bool {
        self.present
    }
}

impl Life for CoachProposal {
    fn present(&self) -> bool {
        self.present
    }
}

impl Life for CoachWriteFate {
    fn present(&self) -> bool {
        self.present
    }
}

#[derive(Default)]
pub struct Coach {
    threads: BTreeMap<ThreadId, CoachThread>,
    messages: BTreeMap<MessageId, CoachMessage>,
    proposals: BTreeMap<ProposalId, CoachProposal>,
    write_fates: BTreeMap<WriteFateId, CoachWriteFate>,
    thread_messages: BTreeMap<ThreadId, Vec<MessageId>>,
    thread_proposals: BTreeMap<ThreadId, Vec<ProposalId>>,
    message_write_fates: BTreeMap<MessageId, Vec<WriteFateId>>,
    tree_threads: BTreeMap<TreeId, Vec<ThreadId>>,
    tree_proposals: BTreeMap<TreeId, Vec<ProposalId>>,
}

impl Coach {
    pub fn new(
        threads: Vec<CoachThread>,
        messages: Vec<CoachMessage>,
        proposals: Vec<CoachProposal>,
        write_fates: Vec<CoachWriteFate>,
    ) -> Result<Coach, CoachError> {
        let mut threads_by_id = BTreeMap::new();
        for thread in threads {
            let id = thread.id().clone();
            if threads_by_id.insert(id.clone(), thread).is_some() {
                return Err(CoachError::DuplicateThread(id));
            }
        }

        let mut messages_by_id = BTreeMap::new();
        for message in messages {
            let id = message.id().clone();
            if messages_by_id.insert(id.clone(), message).is_some() {
                return Err(CoachError::DuplicateMessage(id));
            }
        }

        let mut proposals_by_id = BTreeMap::new();
        for proposal in proposals {
            let id = proposal.id().clone();
            if proposals_by_id.insert(id.clone(), proposal).is_some() {
                return Err(CoachError::DuplicateProposal(id));
            }
        }

        let mut write_fates_by_id = BTreeMap::new();
        for write_fate in write_fates {
            let id = write_fate.id().clone();
            if write_fates_by_id.insert(id.clone(), write_fate).is_some() {
                return Err(CoachError::DuplicateWriteFate(id));
            }
        }

        let mut thread_messages: BTreeMap<ThreadId, Vec<MessageId>> = BTreeMap::new();
        for message in messages_by_id.values() {
            thread_messages.entry(message.thread().clone()).or_default().push(message.id().clone());
        }

        let mut thread_proposals: BTreeMap<ThreadId, Vec<ProposalId>> = BTreeMap::new();
        let mut tree_proposals: BTreeMap<TreeId, Vec<ProposalId>> = BTreeMap::new();
        for proposal in proposals_by_id.values() {
            thread_proposals
                .entry(proposal.thread().clone())
                .or_default()
                .push(proposal.id().clone());
            tree_proposals.entry(proposal.tree()).or_default().push(proposal.id().clone());
        }

        let mut message_write_fates: BTreeMap<MessageId, Vec<WriteFateId>> = BTreeMap::new();
        for write_fate in write_fates_by_id.values() {
            message_write_fates
                .entry(write_fate.message().clone())
                .or_default()
                .push(write_fate.id().clone());
        }

        let mut tree_threads: BTreeMap<TreeId, Vec<ThreadId>> = BTreeMap::new();
        for thread in threads_by_id.values() {
            if let Some(tree) = thread.tree() {
                tree_threads.entry(tree).or_default().push(thread.id().clone());
            }
        }

        Ok(Coach {
            threads: threads_by_id,
            messages: messages_by_id,
            proposals: proposals_by_id,
            write_fates: write_fates_by_id,
            thread_messages,
            thread_proposals,
            message_write_fates,
            tree_threads,
            tree_proposals,
        })
    }

    pub fn threads(&self) -> Vec<&CoachThread> {
        self.threads.values().collect()
    }

    pub fn messages(&self) -> Vec<&CoachMessage> {
        self.messages.values().collect()
    }

    pub fn thread(&self, id: &ThreadId) -> Option<&CoachThread> {
        self.threads.get(id)
    }

    pub fn message(&self, id: &MessageId) -> Option<&CoachMessage> {
        self.messages.get(id)
    }

    pub fn thread_messages(&self, thread: &ThreadId) -> Vec<&CoachMessage> {
        self.thread_messages
            .get(thread)
            .into_iter()
            .flatten()
            .filter_map(|message| self.messages.get(message))
            .collect()
    }

    pub fn thread_proposals(&self, thread: &ThreadId) -> Vec<&CoachProposal> {
        self.thread_proposals
            .get(thread)
            .into_iter()
            .flatten()
            .filter_map(|proposal| self.proposals.get(proposal))
            .collect()
    }

    pub fn message_write_fates(&self, message: &MessageId) -> Vec<&CoachWriteFate> {
        self.message_write_fates
            .get(message)
            .into_iter()
            .flatten()
            .filter_map(|write_fate| self.write_fates.get(write_fate))
            .collect()
    }

    pub fn tree_threads(&self, tree: TreeId) -> Vec<&CoachThread> {
        self.tree_threads
            .get(&tree)
            .into_iter()
            .flatten()
            .filter_map(|thread| self.threads.get(thread))
            .collect()
    }

    pub fn tree_proposals(&self, tree: TreeId) -> Vec<&CoachProposal> {
        self.tree_proposals
            .get(&tree)
            .into_iter()
            .flatten()
            .filter_map(|proposal| self.proposals.get(proposal))
            .collect()
    }
}

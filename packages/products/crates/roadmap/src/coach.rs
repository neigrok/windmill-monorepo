use std::collections::BTreeMap;

use crate::errors::CoachError;
use crate::ids::{MessageId, ProposalId, ReplicaId, StepId, ThreadId, TreeId, WriteFateId};
use crate::records::Life;
use crate::time::EpochMillis;

// A JSON value Coach carries whole and the domain never reads, as its canonical text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Payload(String);

impl Payload {
    pub fn new(canonical: &str) -> Payload {
        Payload(canonical.to_owned())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageRole {
    Person,
    Coach,
}

impl MessageRole {
    pub fn all() -> [MessageRole; 2] {
        [MessageRole::Person, MessageRole::Coach]
    }

    pub fn name(self) -> &'static str {
        match self {
            MessageRole::Person => "person",
            MessageRole::Coach => "coach",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProposalState {
    Pending,
    Rejected,
    Stale,
    Replaced,
    Applied,
}

impl ProposalState {
    pub fn all() -> [ProposalState; 5] {
        [
            ProposalState::Pending,
            ProposalState::Rejected,
            ProposalState::Stale,
            ProposalState::Replaced,
            ProposalState::Applied,
        ]
    }

    pub fn name(self) -> &'static str {
        match self {
            ProposalState::Pending => "pending",
            ProposalState::Rejected => "rejected",
            ProposalState::Stale => "stale",
            ProposalState::Replaced => "replaced",
            ProposalState::Applied => "applied",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteFateKind {
    Undone,
    Refused,
}

impl WriteFateKind {
    pub fn all() -> [WriteFateKind; 2] {
        [WriteFateKind::Undone, WriteFateKind::Refused]
    }

    pub fn name(self) -> &'static str {
        match self {
            WriteFateKind::Undone => "undone",
            WriteFateKind::Refused => "refused",
        }
    }
}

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
    pub fn all() -> [MessageState; 6] {
        [
            MessageState::Running,
            MessageState::Interrupted,
            MessageState::Completed,
            MessageState::Declined,
            MessageState::Failed,
            MessageState::Stopped,
        ]
    }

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

    // Whether the next question tells the model of a turn that stands so. A declined one it does not: the provider usually declines a conversation that still holds it.
    pub fn is_remembered(self) -> bool {
        match self {
            MessageState::Completed
            | MessageState::Failed
            | MessageState::Stopped
            | MessageState::Interrupted => true,
            MessageState::Running | MessageState::Declined => false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoachThread {
    id: ThreadId,
    present: bool,
    tree: Option<TreeId>,
    step: Option<StepId>,
    title: Option<String>,
}

impl CoachThread {
    pub fn new(id: ThreadId, tree: Option<TreeId>) -> CoachThread {
        CoachThread {
            id,
            present: true,
            tree,
            step: None,
            title: None,
        }
    }

    pub fn with_present(self, present: bool) -> CoachThread {
        CoachThread { present, ..self }
    }

    pub fn with_step(self, step: Option<StepId>) -> CoachThread {
        CoachThread { step, ..self }
    }

    pub fn with_title(self, title: Option<String>) -> CoachThread {
        CoachThread { title, ..self }
    }

    pub fn id(&self) -> &ThreadId {
        &self.id
    }

    pub fn tree(&self) -> Option<TreeId> {
        self.tree
    }

    pub fn step(&self) -> Option<&StepId> {
        self.step.as_ref()
    }

    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }
}

// A Coach record's parent is optional: a spent record keeps no fields, so one a delta brings back names none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoachMessage {
    id: MessageId,
    present: bool,
    thread: Option<ThreadId>,
    state: MessageState,
    role: Option<MessageRole>,
    replica: Option<ReplicaId>,
    text: Option<String>,
    truncated: bool,
    refusal: Option<String>,
    calls: Option<Payload>,
    receipts: Option<Payload>,
    proposal: Option<ProposalId>,
    pictures: Option<Payload>,
    at: Option<EpochMillis>,
}

impl CoachMessage {
    pub fn new(id: MessageId, thread: Option<ThreadId>, state: MessageState) -> CoachMessage {
        CoachMessage {
            id,
            present: true,
            thread,
            state,
            role: None,
            replica: None,
            text: None,
            truncated: false,
            refusal: None,
            calls: None,
            receipts: None,
            proposal: None,
            pictures: None,
            at: None,
        }
    }

    pub fn with_present(self, present: bool) -> CoachMessage {
        CoachMessage { present, ..self }
    }

    pub fn with_role(self, role: Option<MessageRole>) -> CoachMessage {
        CoachMessage { role, ..self }
    }

    pub fn with_replica(self, replica: Option<ReplicaId>) -> CoachMessage {
        CoachMessage { replica, ..self }
    }

    pub fn with_text(self, text: Option<String>) -> CoachMessage {
        CoachMessage { text, ..self }
    }

    pub fn with_truncated(self, truncated: bool) -> CoachMessage {
        CoachMessage { truncated, ..self }
    }

    pub fn with_refusal(self, refusal: Option<String>) -> CoachMessage {
        CoachMessage { refusal, ..self }
    }

    pub fn with_calls(self, calls: Option<Payload>) -> CoachMessage {
        CoachMessage { calls, ..self }
    }

    pub fn with_receipts(self, receipts: Option<Payload>) -> CoachMessage {
        CoachMessage { receipts, ..self }
    }

    pub fn with_proposal(self, proposal: Option<ProposalId>) -> CoachMessage {
        CoachMessage { proposal, ..self }
    }

    pub fn with_pictures(self, pictures: Option<Payload>) -> CoachMessage {
        CoachMessage { pictures, ..self }
    }

    pub fn with_at(self, at: Option<EpochMillis>) -> CoachMessage {
        CoachMessage { at, ..self }
    }

    pub fn role(&self) -> Option<MessageRole> {
        self.role
    }

    pub fn replica(&self) -> Option<&ReplicaId> {
        self.replica.as_ref()
    }

    pub fn text(&self) -> Option<&str> {
        self.text.as_deref()
    }

    pub fn truncated(&self) -> bool {
        self.truncated
    }

    pub fn refusal(&self) -> Option<&str> {
        self.refusal.as_deref()
    }

    pub fn calls(&self) -> Option<&Payload> {
        self.calls.as_ref()
    }

    pub fn receipts(&self) -> Option<&Payload> {
        self.receipts.as_ref()
    }

    pub fn proposal(&self) -> Option<&ProposalId> {
        self.proposal.as_ref()
    }

    pub fn pictures(&self) -> Option<&Payload> {
        self.pictures.as_ref()
    }

    pub fn at(&self) -> Option<EpochMillis> {
        self.at
    }

    pub fn id(&self) -> &MessageId {
        &self.id
    }

    pub fn thread(&self) -> Option<&ThreadId> {
        self.thread.as_ref()
    }

    pub fn state(&self) -> MessageState {
        self.state
    }

    // An answer that stopped before Coach was done.
    pub fn is_unfinished(&self) -> bool {
        self.role == Some(MessageRole::Coach)
            && (self.truncated || self.state != MessageState::Completed)
    }

    pub fn turn_ended(&self) -> bool {
        MessageState::turn_ended().contains(&self.state)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoachProposal {
    id: ProposalId,
    present: bool,
    thread: Option<ThreadId>,
    tree: Option<TreeId>,
    message: Option<MessageId>,
    base: Option<Payload>,
    changes: Option<Payload>,
    state: ProposalState,
    undone: bool,
}

impl CoachProposal {
    pub fn new(id: ProposalId, thread: Option<ThreadId>, tree: Option<TreeId>) -> CoachProposal {
        CoachProposal {
            id,
            present: true,
            thread,
            tree,
            message: None,
            base: None,
            changes: None,
            state: ProposalState::Pending,
            undone: false,
        }
    }

    pub fn with_present(self, present: bool) -> CoachProposal {
        CoachProposal { present, ..self }
    }

    pub fn with_message(self, message: Option<MessageId>) -> CoachProposal {
        CoachProposal { message, ..self }
    }

    pub fn with_base(self, base: Option<Payload>) -> CoachProposal {
        CoachProposal { base, ..self }
    }

    pub fn with_changes(self, changes: Option<Payload>) -> CoachProposal {
        CoachProposal { changes, ..self }
    }

    pub fn with_state(self, state: ProposalState) -> CoachProposal {
        CoachProposal { state, ..self }
    }

    pub fn with_undone(self, undone: bool) -> CoachProposal {
        CoachProposal { undone, ..self }
    }

    pub fn message(&self) -> Option<&MessageId> {
        self.message.as_ref()
    }

    pub fn base(&self) -> Option<&Payload> {
        self.base.as_ref()
    }

    pub fn changes(&self) -> Option<&Payload> {
        self.changes.as_ref()
    }

    pub fn state(&self) -> ProposalState {
        self.state
    }

    pub fn undone(&self) -> bool {
        self.undone
    }

    pub fn id(&self) -> &ProposalId {
        &self.id
    }

    pub fn thread(&self) -> Option<&ThreadId> {
        self.thread.as_ref()
    }

    pub fn tree(&self) -> Option<TreeId> {
        self.tree
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoachWriteFate {
    id: WriteFateId,
    present: bool,
    message: Option<MessageId>,
    receipt: Option<u64>,
    fate: Option<WriteFateKind>,
    code: Option<String>,
}

impl CoachWriteFate {
    pub fn new(id: WriteFateId, message: Option<MessageId>) -> CoachWriteFate {
        CoachWriteFate {
            id,
            present: true,
            message,
            receipt: None,
            fate: None,
            code: None,
        }
    }

    pub fn with_present(self, present: bool) -> CoachWriteFate {
        CoachWriteFate { present, ..self }
    }

    pub fn with_receipt(self, receipt: Option<u64>) -> CoachWriteFate {
        CoachWriteFate { receipt, ..self }
    }

    pub fn with_fate(self, fate: Option<WriteFateKind>) -> CoachWriteFate {
        CoachWriteFate { fate, ..self }
    }

    pub fn with_code(self, code: Option<String>) -> CoachWriteFate {
        CoachWriteFate { code, ..self }
    }

    pub fn receipt(&self) -> Option<u64> {
        self.receipt
    }

    pub fn fate(&self) -> Option<WriteFateKind> {
        self.fate
    }

    pub fn code(&self) -> Option<&str> {
        self.code.as_deref()
    }

    pub fn id(&self) -> &WriteFateId {
        &self.id
    }

    pub fn message(&self) -> Option<&MessageId> {
        self.message.as_ref()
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
            if let Some(thread) = message.thread() {
                thread_messages.entry(thread.clone()).or_default().push(message.id().clone());
            }
        }

        let mut thread_proposals: BTreeMap<ThreadId, Vec<ProposalId>> = BTreeMap::new();
        let mut tree_proposals: BTreeMap<TreeId, Vec<ProposalId>> = BTreeMap::new();
        for proposal in proposals_by_id.values() {
            if let Some(thread) = proposal.thread() {
                thread_proposals.entry(thread.clone()).or_default().push(proposal.id().clone());
            }
            if let Some(tree) = proposal.tree() {
                tree_proposals.entry(tree).or_default().push(proposal.id().clone());
            }
        }

        let mut message_write_fates: BTreeMap<MessageId, Vec<WriteFateId>> = BTreeMap::new();
        for write_fate in write_fates_by_id.values() {
            if let Some(message) = write_fate.message() {
                message_write_fates
                    .entry(message.clone())
                    .or_default()
                    .push(write_fate.id().clone());
            }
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

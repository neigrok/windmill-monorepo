use product_roadmap::coach::{
    CoachMessage, CoachProposal, CoachThread, CoachWriteFate, MessageRole, ProposalState,
};
use product_roadmap::ids::ThreadId;

use crate::coach::proposals::held_proposal::HeldProposals;

// One conversation as the phone draws it: its messages in the order they were said, and what became of the writes they tell of.
#[derive(Clone, PartialEq)]
pub struct Conversation {
    thread: CoachThread,
    messages: Vec<CoachMessage>,
    fates: Vec<CoachWriteFate>,
    // In the order they were made, each as it stands for the person.
    proposals: Vec<(CoachProposal, ProposalState)>,
}

impl Conversation {
    pub fn new(
        thread: CoachThread,
        mut messages: Vec<CoachMessage>,
        fates: Vec<CoachWriteFate>,
        proposals: &HeldProposals,
    ) -> Conversation {
        // A question and its answer begin at one moment, and the question was said first.
        messages.sort_by_key(|message| {
            let is_coach = message.role() == Some(MessageRole::Coach);
            (message.at(), is_coach, message.id().clone())
        });

        let mut ordered = Vec::new();
        for message in &messages {
            let of_message = fates.iter().filter(|fate| fate.message() == Some(message.id()));
            let mut of_message: Vec<CoachWriteFate> = of_message.cloned().collect();
            of_message.sort_by_key(|fate| (fate.receipt(), fate.id().clone()));
            ordered.extend(of_message);
        }
        let made = proposals.of_thread(thread.id()).into_iter();
        let made = made.map(|held| (held.proposal().clone(), proposals.shown(held)));
        Conversation {
            proposals: made.collect(),
            thread,
            messages,
            fates: ordered,
        }
    }

    pub fn id(&self) -> &ThreadId {
        self.thread.id()
    }

    pub fn thread(&self) -> &CoachThread {
        &self.thread
    }

    pub fn messages(&self) -> &[CoachMessage] {
        &self.messages
    }

    // The turns that the next question is told of, oldest first: each question with its answer.
    pub fn remembered(&self) -> Vec<CoachMessage> {
        let is_coach = |message: &CoachMessage| message.role() == Some(MessageRole::Coach);
        let turns = self.messages.windows(2).filter(|pair| {
            let [question, answer] = pair else {
                return false;
            };
            !is_coach(question) && is_coach(answer) && answer.state().is_remembered()
        });

        turns.flatten().cloned().collect()
    }

    pub fn proposals(&self) -> &[(CoachProposal, ProposalState)] {
        &self.proposals
    }

    pub fn fates(&self) -> &[CoachWriteFate] {
        &self.fates
    }
}

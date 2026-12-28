use product_roadmap::coach::{CoachMessage, CoachThread, CoachWriteFate, MessageRole};
use product_roadmap::ids::ThreadId;

// One conversation as the phone draws it: its messages in the order they were said, and what became of the writes they tell of.
#[derive(Clone, PartialEq)]
pub struct Conversation {
    thread: CoachThread,
    messages: Vec<CoachMessage>,
    fates: Vec<CoachWriteFate>,
}

impl Conversation {
    pub fn new(
        thread: CoachThread,
        mut messages: Vec<CoachMessage>,
        fates: Vec<CoachWriteFate>,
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
        Conversation {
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

    pub fn fates(&self) -> &[CoachWriteFate] {
        &self.fates
    }
}

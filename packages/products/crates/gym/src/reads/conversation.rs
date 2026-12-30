use crate::coach::{Message, Role};

// The messages of one conversation, in the order they were said.
pub struct Conversation(Vec<Message>);

impl Conversation {
    // As much of a conversation as the next question carries with it.
    const TURNS: usize = 24;
    const BYTES: usize = 24_000;

    pub fn new(mut messages: Vec<Message>) -> Conversation {
        messages.sort_by(Message::compare_said);

        Conversation(messages)
    }

    pub fn messages(&self) -> &[Message] {
        &self.0
    }

    // The newest turns that the next question is told, oldest first, with no more of them than fit. A turn is told whole or not at all.
    pub fn recent(&self) -> Vec<Message> {
        let mut turns: Vec<[&Message; 2]> = Vec::new();
        let mut bytes = 0;
        for pair in self.0.windows(2).rev() {
            let [question, answer] = pair else {
                continue;
            };
            let is_turn = question.role() == Role::Lifter
                && answer.role() == Role::Coach
                && answer.state().is_remembered();
            if !is_turn {
                continue;
            }

            bytes += question.text().len() + answer.text().len();
            if turns.len() == Conversation::TURNS || bytes > Conversation::BYTES {
                break;
            }
            turns.push([question, answer]);
        }

        turns.into_iter().rev().flatten().cloned().collect()
    }

    pub fn last_question(&self) -> Option<&Message> {
        self.0.iter().rfind(|message| message.role() == Role::Lifter)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coach::MessageState;
    use crate::ids::{MessageId, ThreadId};
    use crate::time::EpochMillis;

    fn said(role: Role, at: u64, text: &str, state: MessageState) -> Message {
        let id = MessageId::new(&format!("{}-{at:08}", role.name())).unwrap();
        let thread = ThreadId::new("thread-01").unwrap();

        Message::new(id, thread, role, EpochMillis::new(at))
            .with_text(text.to_owned())
            .with_state(state)
    }

    fn turn(at: u64, question: &str, answer: &str, state: MessageState) -> [Message; 2] {
        let question = said(Role::Lifter, at, question, MessageState::Running);
        [said(Role::Coach, at, answer, state), question]
    }

    fn told(messages: Vec<Message>) -> Vec<String> {
        let recent = Conversation::new(messages).recent();
        recent.iter().map(|message| message.text().to_owned()).collect()
    }

    #[test]
    fn a_question_carries_the_turns_before_it_however_they_ended_but_one_declined_or_still_running()
    {
        let messages = [
            turn(1000, "Big task?", "Do it.", MessageState::Completed),
            turn(2000, "Failed task?", "Half", MessageState::Failed),
            turn(3000, "Stopped task?", "", MessageState::Stopped),
            turn(4000, "Lost task?", "Lost", MessageState::Interrupted),
            turn(5000, "Declined task?", "No.", MessageState::Declined),
            turn(6000, "Small task?", "So far", MessageState::Running),
        ];
        let messages = messages.concat();
        let last = Conversation::new(messages.clone());

        assert_eq!(
            told(messages),
            [
                "Big task?",
                "Do it.",
                "Failed task?",
                "Half",
                "Stopped task?",
                "",
                "Lost task?",
                "Lost"
            ]
        );
        assert_eq!(last.last_question().map(Message::text), Some("Small task?"));
    }

    #[test]
    fn messages_of_one_moment_stand_by_who_spoke_and_then_by_id() {
        let said = |role: Role, id: &str| {
            let thread = ThreadId::new("thread-01").unwrap();
            Message::new(
                MessageId::new(id).unwrap(),
                thread,
                role,
                EpochMillis::new(1000),
            )
        };
        let messages = vec![
            said(Role::Coach, "a-answer"),
            said(Role::Lifter, "c-question"),
            said(Role::Lifter, "b-question"),
        ];

        let conversation = Conversation::new(messages);
        let order: Vec<&str> =
            conversation.messages().iter().map(|message| message.id().as_str()).collect();

        assert_eq!(order, ["b-question", "c-question", "a-answer"]);
    }

    #[test]
    fn no_more_turns_are_carried_than_fit_and_none_of_them_in_part() {
        let answered = |at: u64, answer: &str| turn(at, "", answer, MessageState::Completed);
        let many: Vec<Message> = (0..25).flat_map(|at| answered(at, &at.to_string())).collect();
        let many = told(many);
        assert_eq!(many.len(), 48);
        assert_eq!(many[..2], ["", "1"]);

        let half = "a".repeat(12_000);
        let full = [answered(1, "old"), answered(2, &half), answered(3, &half)];
        assert_eq!(told(full.concat()), ["", &half, "", &half]);
        let past = [answered(1, "old"), answered(2, &"a".repeat(24_001))];
        assert_eq!(told(past.concat()), Vec::<String>::new());
    }
}

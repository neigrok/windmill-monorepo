use device_coach::asked::SentPicture;
use device_coach::picture::PictureRow;
use product_gym::coach::{Held, Message, MessageState, Role};
use product_gym::coach_calls::TurnCalls;

// A message of a conversation as the phone draws it.
#[derive(Clone, Debug, PartialEq)]
pub struct CoachMessage {
    message: Message,
    is_truncated: bool,
    pictures: Vec<SentPicture>,
}

impl CoachMessage {
    pub fn new(message: Message, is_truncated: bool, pictures: Vec<SentPicture>) -> CoachMessage {
        CoachMessage {
            message,
            is_truncated,
            pictures,
        }
    }

    pub fn message(&self) -> &Message {
        &self.message
    }

    pub fn is_truncated(&self) -> bool {
        self.is_truncated
    }

    pub fn pictures(&self) -> &[SentPicture] {
        &self.pictures
    }

    pub fn is_answer(&self) -> bool {
        self.message.role() == Role::Coach
    }

    // An answer that stopped before Coach was done.
    pub fn is_unfinished(&self) -> bool {
        self.is_answer() && (self.is_truncated || self.message.state() != MessageState::Completed)
    }

    // None where its calls or its receipt cannot be read. It is drawn with its words alone, and nothing is built on the rest.
    pub fn calls(&self) -> Option<TurnCalls> {
        if let Some(Held::OffShape(_)) = self.message.receipt() {
            return None;
        }

        match self.message.calls() {
            Some(Held::Shaped(calls)) => Some(TurnCalls::new(calls.clone())),
            Some(Held::OffShape(_)) => None,
            None => Some(TurnCalls::default()),
        }
    }

    // The phone's rows of the pictures it brought.
    pub fn picture_rows(&self) -> impl Iterator<Item = String> {
        let kept = self.pictures.iter().filter(|picture| picture.is_local_only());

        kept.map(|picture| PictureRow::key(picture.id()))
    }
}

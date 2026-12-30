use device_coach::changes::Changes;
use device_kit::draft::{Draft, RecordWrite};
use product_gym::coach::HeldAnswer;
use product_gym::ids::MessageId;
use sync_core::id::RecordId;
use sync_core::json::Json;
use sync_replica_sqlite::function::WritingDesk;

use crate::coach::records::act::{CoachAct, Decision};
use crate::coach::records::coach_message::CoachMessage;
use crate::coach::records::coach_reading::CoachReading;
use crate::coach::records::record_refusal::RecordRefusal;
use crate::coach::records::turn_message::TurnMessage;
use crate::errors::ReadError;
use crate::records::GymScope;

// The answer so far, while it grows. A turn that is over takes no more of it.
#[derive(Clone)]
pub struct ShowText {
    message: MessageId,
    text: HeldAnswer,
}

impl ShowText {
    pub fn new(message: MessageId, text: &str) -> ShowText {
        ShowText {
            message,
            text: HeldAnswer::new(text),
        }
    }

    pub fn text(&self) -> &HeldAnswer {
        &self.text
    }

    // What the message is to take of it. None where it holds all of it. That an answer was cut is written with the text that was, and never that it was not.
    pub fn written(&self, answer: &CoachMessage) -> Option<RecordWrite> {
        let id = RecordId::named(self.message.as_str());
        let update = RecordWrite::update(GymScope::MESSAGE, id);

        let update = match answer.message().text() == self.text.text() {
            true => update,
            false => update.with_value("text", Json::String(self.text.text().into())),
        };
        let update = match self.text.is_cut() && !answer.is_truncated() {
            true => update.with_value("truncated", Json::Bool(true)),
            false => update,
        };
        (!update.is_empty()).then_some(update)
    }

    pub fn decision(&self, turn: &TurnMessage) -> Decision<Result<(), RecordRefusal>> {
        if let Err(refusal) = turn.answer() {
            return Decision::unchanged(Err(refusal));
        }

        let written = turn.running().ok().and_then(|answer| self.written(answer));
        let draft = written.into_iter().fold(Draft::new(), Draft::with);
        Decision::new(Ok(()), draft)
    }
}

impl CoachAct for ShowText {
    type Made = Result<(), RecordRefusal>;

    const CHANGES: Changes = Changes::AnswerText;

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<Self::Made>, ReadError> {
        let replica = desk.head().replica().as_str().to_owned();
        let turn = CoachReading::new(desk.store())?.turn_message(&self.message, &replica)?;

        Ok(self.decision(&turn))
    }
}

use device_coach::changes::Changes;
use device_kit::draft::{Draft, RecordWrite};
use product_gym::coach::{HeldAnswer, MessageState};
use product_gym::ids::MessageId;
use sync_core::id::RecordId;
use sync_core::json::Json;
use sync_replica_sqlite::function::WritingDesk;

use crate::coach::records::act::{CoachAct, Decision};
use crate::coach::records::call_register::CallRegister;
use crate::coach::records::coach_message::CoachMessage;
use crate::coach::records::coach_reading::CoachReading;
use crate::coach::records::record_refusal::RecordRefusal;
use crate::coach::records::turn_message::TurnMessage;
use crate::errors::ReadError;
use crate::records::GymScope;

// The turn's end with what its answer rests on, and the end of the phone's mark. One that was ended before stays as it ended.
#[derive(Clone)]
pub struct EndTurn {
    message: MessageId,
    state: MessageState,
    // None where the answer stays as its message holds it.
    text: Option<HeldAnswer>,
    is_truncated: bool,
}

impl EndTurn {
    pub fn new(message: MessageId, state: MessageState) -> EndTurn {
        EndTurn {
            message,
            state,
            text: None,
            is_truncated: false,
        }
    }

    pub fn with_answer(self, answer: &str, is_truncated: bool) -> EndTurn {
        EndTurn {
            text: Some(HeldAnswer::new(answer)),
            is_truncated,
            ..self
        }
    }

    // What the message takes. An answer that was cut once is never told of as whole.
    pub fn written(&self, answer: &CoachMessage) -> Result<RecordWrite, RecordRefusal> {
        let calls = answer.calls().ok_or(RecordRefusal::Unreadable(self.message.clone()))?;
        let receipt = CallRegister::written_receipt(&calls.receipt());
        let receipt = receipt.map_err(|bytes| RecordRefusal::ReceiptTooLong { bytes })?;

        let is_cut = self.text.as_ref().is_some_and(HeldAnswer::is_cut);
        let is_truncated = answer.is_truncated() || self.is_truncated || is_cut;
        let text = self.text.as_ref().map(HeldAnswer::text).unwrap_or(answer.message().text());
        let id = RecordId::named(self.message.as_str());
        Ok(RecordWrite::update(GymScope::MESSAGE, id)
            .with_value("state", Json::String(self.state.name().into()))
            .with_value("text", Json::String(text.into()))
            .with_value("receipt", receipt)
            .with_value("truncated", Json::Bool(is_truncated)))
    }

    pub fn decision(&self, turn: &TurnMessage) -> Decision<Result<(), RecordRefusal>> {
        let answer = match turn.answer() {
            Ok(answer) => answer,
            Err(refusal) => return Decision::unchanged(Err(refusal)),
        };
        if answer.message().state().is_final() {
            return Decision::unchanged(Ok(()));
        }

        match self.written(answer) {
            Ok(end) => {
                let draft = turn.mark().released(&self.message, Draft::new().with(end));
                Decision::new(Ok(()), draft)
            }
            Err(refusal) => Decision::unchanged(Err(refusal)),
        }
    }
}

impl CoachAct for EndTurn {
    type Made = Result<(), RecordRefusal>;

    const CHANGES: Changes = Changes::Product;

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<Self::Made>, ReadError> {
        let replica = desk.head().replica().as_str().to_owned();
        let turn = CoachReading::new(desk.store())?.turn_message(&self.message, &replica)?;

        Ok(self.decision(&turn))
    }
}

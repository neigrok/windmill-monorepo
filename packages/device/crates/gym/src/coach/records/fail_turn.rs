use device_coach::changes::Changes;
use device_kit::draft::{Draft, RecordWrite};
use product_gym::coach::MessageState;
use product_gym::ids::MessageId;
use sync_core::id::RecordId;
use sync_core::json::Json;
use sync_replica_sqlite::function::WritingDesk;

use crate::coach::records::act::{CoachAct, Decision};
use crate::coach::records::coach_reading::CoachReading;
use crate::coach::records::record_refusal::RecordRefusal;
use crate::coach::records::turn_message::TurnMessage;
use crate::errors::ReadError;
use crate::records::GymScope;

// The end of a turn whose own end its record refused: its state alone, which no rule refuses, so no turn runs for ever.
#[derive(Clone)]
pub struct FailTurn {
    message: MessageId,
}

impl FailTurn {
    pub fn new(message: MessageId) -> FailTurn {
        FailTurn { message }
    }

    pub fn written(&self) -> RecordWrite {
        let failed = Json::String(MessageState::Failed.name().into());
        let id = RecordId::named(self.message.as_str());

        RecordWrite::update(GymScope::MESSAGE, id).with_value("state", failed)
    }

    pub fn decision(&self, turn: &TurnMessage) -> Decision<Result<(), RecordRefusal>> {
        match turn.answer() {
            Ok(answer) if answer.message().state().is_final() => Decision::unchanged(Ok(())),
            Ok(_) => {
                let draft = Draft::new().with(self.written());
                Decision::new(Ok(()), turn.mark().released(&self.message, draft))
            }
            Err(refusal) => Decision::unchanged(Err(refusal)),
        }
    }
}

impl CoachAct for FailTurn {
    type Made = Result<(), RecordRefusal>;

    const CHANGES: Changes = Changes::Product;

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<Self::Made>, ReadError> {
        let replica = desk.head().replica().as_str().to_owned();
        let turn = CoachReading::new(desk.store())?.turn_message(&self.message, &replica)?;

        Ok(self.decision(&turn))
    }
}

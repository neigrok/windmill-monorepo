use device_kit::draft::{Draft, RecordWrite};
use product_roadmap::ids::{MessageId, ReplicaId};
use sync_core::id::RecordId;
use sync_core::json::Json;
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, RoadmapAct};
use crate::coach::records::coach_reading::CoachReading;
use crate::coach::records::record_refusal::RecordRefusal;
use crate::coach::records::turn_message::TurnMessage;
use crate::drawn::{DrawnRecord, RoadmapScope};
use crate::errors::ActError;
use crate::reading::RoadmapReading;

// The answer so far, on Coach's message. A turn that ended, or that another device writes, takes none.
#[derive(Clone)]
pub struct ShowText {
    message: MessageId,
    text: String,
}

impl ShowText {
    pub const MAX_BYTES: usize = 131_072;

    pub fn new(message: MessageId, text: String) -> ShowText {
        ShowText { message, text }
    }

    pub fn decision(&self, turn: &TurnMessage) -> Decision<Result<(), RecordRefusal>> {
        let coach = match turn.coach() {
            Ok(coach) => coach,
            Err(refusal) => return Decision::new(Err(refusal), None),
        };
        if !turn.is_ours() || coach.text().unwrap_or_default() == self.text {
            return Decision::new(Ok(()), None);
        }
        let bytes = self.text.len();
        if bytes > ShowText::MAX_BYTES {
            return Decision::new(Err(RecordRefusal::AnswerTooLong { bytes }), None);
        }

        let id = RecordId::named(self.message.as_str());
        let text = Json::String(self.text.as_str().into());
        let update = RecordWrite::update(DrawnRecord::MESSAGE, id).with_value("text", text);
        Decision::new(
            Ok(()),
            Some((RoadmapScope::Account, Draft::new().with(update))),
        )
    }
}

impl RoadmapAct for ShowText {
    type Made = Result<(), RecordRefusal>;

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<Self::Made>, ActError> {
        let replica = ReplicaId::new(desk.head().replica().as_str());
        let mut reading = RoadmapReading::new(desk.store())?;
        let turn = CoachReading::new(&mut reading).turn_message(&self.message, replica)?;

        Ok(self.decision(&turn))
    }
}

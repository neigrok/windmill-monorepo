use device_kit::draft::{Draft, RecordWrite};
use product_roadmap::coach::MessageState;
use product_roadmap::ids::{MessageId, ReplicaId};
use sync_core::id::RecordId;
use sync_core::json::Json;
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, RoadmapAct};
use crate::coach::records::coach_reading::CoachReading;
use crate::coach::records::record_refusal::RecordRefusal;
use crate::coach::records::running_mark::RunningMark;
use crate::coach::records::turn_message::TurnMessage;
use crate::drawn::{DrawnRecord, RoadmapScope};
use crate::errors::ActError;
use crate::reading::RoadmapReading;

// A turn whose own end was refused ends all the same, by its state alone, which no rule refuses. So none runs for ever.
#[derive(Clone)]
pub struct FailTurn {
    message: MessageId,
}

impl FailTurn {
    pub fn new(message: MessageId) -> FailTurn {
        FailTurn { message }
    }

    pub fn decision(&self, turn: &TurnMessage) -> Decision<Result<(), RecordRefusal>> {
        let coach = match turn.coach() {
            Ok(coach) => coach,
            Err(refusal) => return Decision::new(Err(refusal), None),
        };
        if coach.turn_ended() {
            return Decision::new(Ok(()), None);
        }

        let failed = Json::String(MessageState::Failed.name().into());
        let id = RecordId::named(self.message.as_str());
        let update = RecordWrite::update(DrawnRecord::MESSAGE, id).with_value("state", failed);
        let draft = Draft::new().with(update);
        let is_done_with = turn.is_marked() && !turn.mark().is_some_and(|mark| mark.has_rest());
        let draft = match is_done_with {
            true => draft.with_device_row(&RunningMark::key(&self.message), None),
            false => draft,
        };
        Decision::new(Ok(()), Some((RoadmapScope::Account, draft)))
    }
}

impl RoadmapAct for FailTurn {
    type Made = Result<(), RecordRefusal>;

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<Self::Made>, ActError> {
        let replica = ReplicaId::new(desk.head().replica().as_str());
        let mut reading = RoadmapReading::new(desk.store())?;
        let turn = CoachReading::new(&mut reading).turn_message(&self.message, replica)?;

        Ok(self.decision(&turn))
    }
}

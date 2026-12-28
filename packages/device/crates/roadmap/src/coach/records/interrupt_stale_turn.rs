use device_coach::end::AbandonedTurn;
use device_kit::draft::{Draft, RecordWrite};
use product_roadmap::coach::MessageState;
use product_roadmap::ids::{MessageId, ReplicaId};
use product_roadmap::time::EpochMillis;
use sync_core::id::RecordId;
use sync_core::json::Json;
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, RoadmapAct};
use crate::coach::records::coach_reading::CoachReading;
use crate::coach::records::turn_message::TurnMessage;
use crate::drawn::{DrawnRecord, RoadmapScope};
use crate::errors::ActError;
use crate::reading::RoadmapReading;

// Ends a turn that some device left running and nobody has written to for long, by the server's clock. It makes known whether it did.
#[derive(Clone)]
pub struct InterruptStaleTurn {
    message: MessageId,
    server_now: EpochMillis,
}

impl InterruptStaleTurn {
    pub fn new(message: MessageId, server_now: EpochMillis) -> InterruptStaleTurn {
        InterruptStaleTurn {
            message,
            server_now,
        }
    }

    // One this phone marks is its own to end.
    pub fn decision(&self, turn: &TurnMessage, written_at: Option<EpochMillis>) -> Decision<bool> {
        let is_running = turn.coach().is_ok_and(|coach| coach.state() == MessageState::Running);
        let written_at = written_at.map(EpochMillis::millis);
        let is_abandoned = AbandonedTurn::is_one(Some(self.server_now.millis()), written_at);
        if !is_running || turn.is_marked() || !is_abandoned {
            return Decision::new(false, None);
        }

        let interrupted = Json::String(MessageState::Interrupted.name().into());
        let id = RecordId::named(self.message.as_str());
        let update = RecordWrite::update(DrawnRecord::MESSAGE, id);
        let draft = Draft::new().with(update.with_value("state", interrupted));
        Decision::new(true, Some((RoadmapScope::Account, draft)))
    }
}

impl RoadmapAct for InterruptStaleTurn {
    type Made = bool;

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<bool>, ActError> {
        let replica = ReplicaId::new(desk.head().replica().as_str());
        let mut reading = RoadmapReading::new(desk.store())?;
        let mut reading = CoachReading::new(&mut reading);
        let turn = reading.turn_message(&self.message, replica)?;
        let written_at = reading.written_at(&self.message)?;

        Ok(self.decision(&turn, written_at))
    }
}

use device_coach::end::AbandonedTurn;
use device_kit::acts::Held;
use device_kit::draft::{Draft, RecordWrite};
use product_roadmap::coach::MessageState;
use product_roadmap::ids::{MessageId, ReplicaId};
use product_roadmap::time::EpochMillis;
use sync_core::id::RecordId;
use sync_core::json::Json;
use sync_replica::clock::ClockReading;
use sync_replica::queries::freshness::Freshness;
use sync_replica_sqlite::errors::TurnError;
use sync_replica_sqlite::function::{LentStore, ReadingFunction, WritingDesk};

use crate::acts::act::{Decision, RoadmapAct};
use crate::coach::records::coach_reading::CoachReading;
use crate::coach::records::turn_message::TurnMessage;
use crate::drawn::{DrawnRecord, RoadmapScope};
use crate::errors::{ActError, ReadingError, Unreadable};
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

// What would end each answer that some device is still writing, at a moment of this phone's. None while the server does not tell of the person's own scope as it changes, for then nobody here knows what its clock reads.
#[derive(Clone)]
pub struct ReadRunningAnswers {
    moment: ClockReading,
}

impl ReadRunningAnswers {
    pub fn new(moment: ClockReading) -> ReadRunningAnswers {
        ReadRunningAnswers { moment }
    }

    fn ends(
        &self,
        reading: &mut RoadmapReading<'_, '_, '_>,
    ) -> Result<Vec<InterruptStaleTurn>, ReadingError> {
        let mut reading = CoachReading::new(reading);
        let server_now = match reading.freshness(&self.moment)? {
            Freshness::Live { server_now } => EpochMillis::new(server_now),
            Freshness::Unknown => return Ok(Vec::new()),
        };

        let answers = reading.running_answers()?.into_iter();
        Ok(answers.map(|answer| InterruptStaleTurn::new(answer, server_now)).collect())
    }
}

impl ReadingFunction for ReadRunningAnswers {
    type Answer = Result<Held<Vec<InterruptStaleTurn>>, Unreadable>;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Self::Answer, TurnError> {
        let ends = RoadmapReading::new(store).and_then(|mut reading| {
            let ends = self.ends(&mut reading)?;
            Ok(Held::new(reading.binding().cloned(), ends))
        });

        ReadingError::answered(ends)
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

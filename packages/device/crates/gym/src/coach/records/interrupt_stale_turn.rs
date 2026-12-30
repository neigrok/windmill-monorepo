use device_coach::changes::Changes;
use device_coach::end::AbandonedTurn;
use device_kit::acts::Held;
use device_kit::draft::{Draft, RecordWrite};
use product_gym::coach::MessageState;
use product_gym::ids::MessageId;
use product_gym::time::EpochMillis;
use sync_core::id::RecordId;
use sync_core::json::Json;
use sync_replica::clock::ClockReading;
use sync_replica::queries::binding::BindingQuery;
use sync_replica::queries::freshness::Freshness;
use sync_replica_sqlite::errors::TurnError;
use sync_replica_sqlite::function::{LentStore, ReadingFunction, WritingDesk};

use crate::coach::records::act::{CoachAct, Decision};
use crate::coach::records::coach_reading::CoachReading;
use crate::coach::records::turn_message::TurnMessage;
use crate::errors::{ReadError, Unreadable};
use crate::records::GymScope;

// Ends a turn that some phone left running and nobody has written to for long, by the server's clock. It makes known whether it did.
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
        let is_running =
            turn.answer().is_ok_and(|answer| answer.message().state() == MessageState::Running);
        let written_at = written_at.map(EpochMillis::millis);
        let is_abandoned = AbandonedTurn::is_one(Some(self.server_now.millis()), written_at);
        if !is_running || turn.mark().names(&self.message) || !is_abandoned {
            return Decision::unchanged(false);
        }

        let interrupted = Json::String(MessageState::Interrupted.name().into());
        let id = RecordId::named(self.message.as_str());
        let update = RecordWrite::update(GymScope::MESSAGE, id).with_value("state", interrupted);
        Decision::new(true, Draft::new().with(update))
    }
}

// What would end each answer that some device is still writing, at a moment of this phone's. None while the server does not tell of the gym as it changes, for then nobody here knows what its clock reads.
#[derive(Clone)]
pub struct ReadRunningAnswers {
    moment: ClockReading,
}

impl ReadRunningAnswers {
    pub fn new(moment: ClockReading) -> ReadRunningAnswers {
        ReadRunningAnswers { moment }
    }

    fn ends(&self, store: &mut LentStore<'_, '_>) -> Result<Vec<InterruptStaleTurn>, ReadError> {
        let mut reading = CoachReading::new(store)?;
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
        let binding = store.read(&BindingQuery)?;
        let ends = self.ends(store);

        ReadError::answered(ends.map(|ends| Held::new(binding, ends)))
    }
}

impl CoachAct for InterruptStaleTurn {
    type Made = bool;

    const CHANGES: Changes = Changes::Product;

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<bool>, ReadError> {
        let replica = desk.head().replica().as_str().to_owned();
        let mut reading = CoachReading::new(desk.store())?;
        let turn = reading.turn_message(&self.message, &replica)?;
        let written_at = reading.written_at(&self.message)?;

        Ok(self.decision(&turn, written_at))
    }
}

#[cfg(test)]
mod tests {
    use product_gym::coach::{Message, Role};
    use product_gym::ids::ThreadId;

    use super::*;
    use crate::coach::records::coach_message::CoachMessage;
    use crate::coach::records::turn_mark::TurnMark;

    #[test]
    fn a_turn_another_phone_left_is_ended_half_an_hour_after_its_last_write() {
        let id = MessageId::new("coach000000001").unwrap();
        let turn = |state: MessageState, marked: Option<&str>| {
            let thread = ThreadId::new("thread00000001").unwrap();
            let message = Message::new(id.clone(), thread, Role::Coach, EpochMillis::new(1000));
            let message = message.with_replica("another phone".to_owned()).with_state(state);
            let marked = marked.map(|marked| Json::String(marked.into()));

            TurnMessage::new(
                id.clone(),
                Some(CoachMessage::new(message, false, vec![])),
                TurnMark::new(marked.as_ref(), None),
                "this phone".to_owned(),
            )
        };
        let stale = InterruptStaleTurn::new(id.clone(), EpochMillis::new(1_801_000));
        let ended = |turn: &TurnMessage, written_at: Option<u64>| {
            let (is_ended, draft) =
                stale.decision(turn, written_at.map(EpochMillis::new)).into_parts();
            assert_eq!(is_ended, !draft.is_empty());
            is_ended
        };

        let running = turn(MessageState::Running, None);
        assert!(ended(&running, Some(1000)));
        assert!(!ended(&running, Some(1001)));
        assert!(!ended(&running, None));
        assert!(!ended(&turn(MessageState::Completed, None), Some(1000)));
        assert!(!ended(
            &turn(MessageState::Running, Some(id.as_str())),
            Some(1000)
        ));
    }
}

use device_coach::changes::Changes;
use device_kit::draft::{Draft, RecordWrite};
use product_gym::coach::MessageState;
use sync_core::id::RecordId;
use sync_core::json::Json;
use sync_replica_sqlite::function::WritingDesk;

use crate::coach::records::act::{CoachAct, Decision};
use crate::coach::records::coach_reading::CoachReading;
use crate::coach::records::turn_mark::TurnMark;
use crate::coach::records::turn_message::TurnMessage;
use crate::errors::ReadError;
use crate::records::GymScope;

// The turn this phone marks, with its answer so far, or none where the turn is this phone's no more: its message is gone, or was ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecoveredTurn {
    mark: TurnMark,
    text: Option<String>,
}

impl RecoveredTurn {
    pub fn mark(&self) -> &TurnMark {
        &self.mark
    }

    pub fn text(&self) -> Option<&str> {
        self.text.as_deref()
    }
}

// Finds the turn that an earlier process left running. The row of a round that is not of that turn is let go of. A turn that another replica runs came with a copy of its phone: where nobody is signed in nothing else would ever end it here, so it is called interrupted.
#[derive(Clone)]
pub struct RecoverTurn;

impl RecoverTurn {
    // Over the message that the mark names, where it names one.
    pub fn decision(
        &self,
        mark: &TurnMark,
        turn: Option<&TurnMessage>,
        is_signed_in: bool,
    ) -> Decision<RecoveredTurn> {
        let running = turn.and_then(|turn| turn.running().ok());
        let recovered = RecoveredTurn {
            mark: mark.clone(),
            text: running.map(|answer| answer.message().text().to_owned()),
        };

        let mut draft = Draft::new();
        if mark.has_stray_round() {
            draft = draft.with_device_row(TurnMark::ROUND, None);
        }
        if let Some(copied) = turn.filter(|turn| !is_signed_in && turn.runs_elsewhere()) {
            let interrupted = Json::String(MessageState::Interrupted.name().into());
            let id = RecordId::named(copied.id().as_str());
            let update = RecordWrite::update(GymScope::MESSAGE, id);
            draft = draft.with(update.with_value("state", interrupted));
        }
        Decision::new(recovered, draft)
    }
}

impl CoachAct for RecoverTurn {
    type Made = RecoveredTurn;

    const CHANGES: Changes = Changes::Product;

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<Self::Made>, ReadError> {
        let replica = desk.head().replica().as_str().to_owned();
        let mut reading = CoachReading::new(desk.store())?;
        let mark = reading.mark()?;
        let turn = match mark.message() {
            Some(message) => Some(reading.turn_message(message, &replica)?),
            None => None,
        };

        let is_signed_in = reading.is_signed_in()?;

        Ok(self.decision(&mark, turn.as_ref(), is_signed_in))
    }
}

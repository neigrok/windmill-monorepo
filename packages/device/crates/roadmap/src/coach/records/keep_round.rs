use device_coach::product::RoundMark;
use device_kit::draft::{Draft, RecordWrite};
use product_roadmap::ids::{MessageId, ReplicaId};
use sync_core::id::RecordId;
use sync_core::json::Json;
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, RoadmapAct};
use crate::coach::ability::RoadmapAbility;
use crate::coach::records::coach_reading::CoachReading;
use crate::coach::records::record_refusal::RecordRefusal;
use crate::coach::records::running_mark::RunningMark;
use crate::coach::records::turn_message::TurnMessage;
use crate::drawn::{DrawnRecord, RoadmapScope};
use crate::errors::ActError;
use crate::reading::RoadmapReading;

// A round begins: the answer so far, and on the phone's row of the turn the round's call and the bytes before it.
#[derive(Clone)]
pub struct KeepRound {
    message: MessageId,
    round: RoundMark,
    text: String,
    latest: Option<RoadmapAbility>,
}

impl KeepRound {
    pub fn new(message: MessageId, round: RoundMark, text: String) -> KeepRound {
        KeepRound {
            message,
            round,
            text,
            latest: None,
        }
    }

    // With what the turn did before it.
    pub fn with_latest(self, latest: Option<RoadmapAbility>) -> KeepRound {
        KeepRound { latest, ..self }
    }

    pub fn decision(&self, turn: &TurnMessage) -> Decision<Result<(), RecordRefusal>> {
        let coach = match turn.coach() {
            Ok(coach) => coach,
            Err(refusal) => return Decision::new(Err(refusal), None),
        };
        let Some(mark) = turn.mark().filter(|_| turn.is_ours()) else {
            return Decision::new(Err(RecordRefusal::Final(self.message.clone())), None);
        };

        let mut draft = Draft::new();
        if coach.text().unwrap_or_default() != self.text {
            let id = RecordId::named(self.message.as_str());
            let update = RecordWrite::update(DrawnRecord::MESSAGE, id);
            draft = draft.with(update.with_value("text", Json::String(self.text.as_str().into())));
        }
        if mark.round() != Some(&self.round) {
            let mark = mark.with_round(self.round.clone(), self.latest);
            draft = draft.with_device_row(&RunningMark::key(&self.message), Some(mark.row()));
        }

        let written = (!draft.is_empty()).then_some((RoadmapScope::Account, draft));
        Decision::new(Ok(()), written)
    }
}

impl RoadmapAct for KeepRound {
    type Made = Result<(), RecordRefusal>;

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<Self::Made>, ActError> {
        let replica = ReplicaId::new(desk.head().replica().as_str());
        let mut reading = RoadmapReading::new(desk.store())?;
        let turn = CoachReading::new(&mut reading).turn_message(&self.message, replica)?;

        Ok(self.decision(&turn))
    }
}

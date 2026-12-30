use device_ai::ids::CallId;
use device_coach::changes::Changes;
use device_coach::product::RoundMark;
use device_kit::draft::Draft;
use product_gym::ids::MessageId;
use sync_replica_sqlite::function::WritingDesk;

use crate::coach::records::act::{CoachAct, Decision};
use crate::coach::records::coach_reading::CoachReading;
use crate::coach::records::record_refusal::RecordRefusal;
use crate::coach::records::show_text::ShowText;
use crate::coach::records::turn_mark::TurnMark;
use crate::coach::records::turn_message::TurnMessage;
use crate::errors::ReadError;

// A round begins: the answer so far on its message, and on the phone the round's call and the bytes of the answer before it.
#[derive(Clone)]
pub struct KeepRound {
    message: MessageId,
    round: RoundMark,
    shown: ShowText,
}

impl KeepRound {
    // The bytes are those of the answer as its message holds it, since a later process counts them there.
    pub fn new(message: MessageId, call: CallId, text: &str) -> KeepRound {
        let shown = ShowText::new(message.clone(), text);
        let bytes_before = shown.text().text().len();

        KeepRound {
            message,
            round: RoundMark::new(call, bytes_before),
            shown,
        }
    }

    pub fn decision(&self, turn: &TurnMessage) -> Decision<Result<(), RecordRefusal>> {
        let answer = match turn.running() {
            Ok(answer) => answer,
            Err(refusal) => return Decision::unchanged(Err(refusal)),
        };
        if !turn.mark().names(&self.message) {
            return Decision::unchanged(Err(RecordRefusal::Final(self.message.clone())));
        }

        let written = self.shown.written(answer);
        let draft = written.into_iter().fold(Draft::new(), Draft::with);
        let draft = match turn.mark().round() == Some(&self.round) {
            true => draft,
            false => {
                let row = TurnMark::round_row(&self.message, &self.round);
                draft.with_device_row(TurnMark::ROUND, Some(row))
            }
        };
        Decision::new(Ok(()), draft)
    }
}

impl CoachAct for KeepRound {
    type Made = Result<(), RecordRefusal>;

    const CHANGES: Changes = Changes::AnswerText;

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<Self::Made>, ReadError> {
        let replica = desk.head().replica().as_str().to_owned();
        let turn = CoachReading::new(desk.store())?.turn_message(&self.message, &replica)?;

        Ok(self.decision(&turn))
    }
}

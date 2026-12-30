use product_gym::coach::MessageState;
use product_gym::coach_calls::TurnCalls;
use product_gym::ids::MessageId;

use crate::coach::records::coach_message::CoachMessage;
use crate::coach::records::record_refusal::RecordRefusal;
use crate::coach::records::turn_mark::TurnMark;

// Coach's message that a turn writes, as an act on the turn finds it, with the phone's mark.
pub struct TurnMessage {
    id: MessageId,
    message: Option<CoachMessage>,
    mark: TurnMark,
    replica: String,
}

impl TurnMessage {
    pub fn new(
        id: MessageId,
        message: Option<CoachMessage>,
        mark: TurnMark,
        replica: String,
    ) -> TurnMessage {
        TurnMessage {
            id,
            message,
            mark,
            replica,
        }
    }

    pub fn id(&self) -> &MessageId {
        &self.id
    }

    pub fn mark(&self) -> &TurnMark {
        &self.mark
    }

    pub fn answer(&self) -> Result<&CoachMessage, RecordRefusal> {
        let answer = self.message.as_ref().filter(|message| message.is_answer());

        answer.ok_or(RecordRefusal::GoneMessage(self.id.clone()))
    }

    // The answer while this phone writes it: its replica began the turn, and it runs, or another device called it interrupted while this one still marks it.
    pub fn running(&self) -> Result<&CoachMessage, RecordRefusal> {
        let answer = self.answer()?;

        let is_running = match answer.message().state() {
            MessageState::Running => true,
            MessageState::Interrupted => self.mark.names(&self.id),
            MessageState::Completed
            | MessageState::Declined
            | MessageState::Failed
            | MessageState::Stopped => false,
        };
        let is_ours = answer.message().replica() == Some(self.replica.as_str());
        match is_running && is_ours {
            true => Ok(answer),
            false => Err(RecordRefusal::Final(self.id.clone())),
        }
    }

    // Whether another replica began the turn, and it runs as far as is known here.
    pub fn runs_elsewhere(&self) -> bool {
        self.answer().is_ok_and(|answer| {
            let message = answer.message();
            message.state() == MessageState::Running
                && message.replica() != Some(self.replica.as_str())
        })
    }

    pub fn running_calls(&self) -> Result<TurnCalls, RecordRefusal> {
        let calls = self.running()?.calls();

        calls.ok_or(RecordRefusal::Unreadable(self.id.clone()))
    }
}

use product_roadmap::coach::{CoachMessage, MessageRole, MessageState};
use product_roadmap::ids::{MessageId, ReplicaId};
use sync_core::json::Json;

use crate::coach::records::record_refusal::RecordRefusal;
use crate::coach::records::running_mark::RunningMark;

// Coach's message that a turn writes, as an act on the turn finds it, with this phone's row of it.
pub struct TurnMessage {
    id: MessageId,
    message: Option<CoachMessage>,
    row: Option<Json>,
    replica: ReplicaId,
}

impl TurnMessage {
    pub fn new(
        id: MessageId,
        message: Option<CoachMessage>,
        row: Option<Json>,
        replica: ReplicaId,
    ) -> TurnMessage {
        TurnMessage {
            id,
            message,
            row,
            replica,
        }
    }

    pub fn id(&self) -> &MessageId {
        &self.id
    }

    // Whether this phone keeps a row of the turn, in whatever shape.
    pub fn is_marked(&self) -> bool {
        self.row.is_some()
    }

    pub fn mark(&self) -> Option<RunningMark> {
        self.row.as_ref().and_then(|row| RunningMark::from_row(self.id.clone(), row))
    }

    pub fn coach(&self) -> Result<&CoachMessage, RecordRefusal> {
        let coach = self.message.as_ref();
        let coach = coach.filter(|message| message.role() == Some(MessageRole::Coach));

        coach.ok_or(RecordRefusal::GoneMessage(self.id.clone()))
    }

    // The phone's row of a turn that it still writes, and that takes more.
    pub fn running(&self) -> Result<RunningMark, RecordRefusal> {
        self.coach()?;

        let mark = self.mark().filter(|_| self.is_ours());
        mark.ok_or(RecordRefusal::Final(self.id.clone()))
    }

    // Whether another replica began the turn, and it runs as far as is known here.
    pub fn runs_elsewhere(&self) -> bool {
        self.coach().is_ok_and(|message| {
            message.state() == MessageState::Running && message.replica() != Some(&self.replica)
        })
    }

    // Whether this phone writes the turn: its replica began it, and it runs, or another device called it interrupted while this one still marks it.
    pub fn is_ours(&self) -> bool {
        let Ok(message) = self.coach() else {
            return false;
        };

        let is_running = match message.state() {
            MessageState::Running => true,
            MessageState::Interrupted => self.is_marked(),
            MessageState::Completed
            | MessageState::Declined
            | MessageState::Failed
            | MessageState::Stopped => false,
        };
        is_running && message.replica() == Some(&self.replica)
    }
}

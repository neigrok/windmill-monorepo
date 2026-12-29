use product_gym::ids::MessageId;
use sync_replica_sqlite::errors::TurnError;
use sync_replica_sqlite::function::{LentStore, ReadingFunction};

use crate::coach::records::coach_message::CoachMessage;
use crate::coach::records::coach_reading::CoachReading;
use crate::errors::{ReadError, Unreadable};

// Coach's message of a turn as it stands. None where it is gone.
#[derive(Clone)]
pub struct ReadTurn {
    message: MessageId,
}

impl ReadTurn {
    pub fn new(message: MessageId) -> ReadTurn {
        ReadTurn { message }
    }
}

impl ReadingFunction for ReadTurn {
    type Answer = Result<Option<CoachMessage>, Unreadable>;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Self::Answer, TurnError> {
        let message =
            CoachReading::new(store).and_then(|mut reading| reading.message(&self.message));

        ReadError::answered(message)
    }
}

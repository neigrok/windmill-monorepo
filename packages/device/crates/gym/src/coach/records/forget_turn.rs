use device_coach::changes::Changes;
use device_kit::draft::Draft;
use product_gym::ids::MessageId;
use sync_replica_sqlite::function::WritingDesk;

use crate::coach::records::act::{CoachAct, Decision};
use crate::coach::records::coach_reading::CoachReading;
use crate::coach::records::turn_mark::TurnMark;
use crate::errors::ReadError;

// Lets go of the mark of a turn that is this phone's no more. The mark of another turn stays.
#[derive(Clone)]
pub struct ForgetTurn {
    message: MessageId,
}

impl ForgetTurn {
    pub fn new(message: MessageId) -> ForgetTurn {
        ForgetTurn { message }
    }

    pub fn decision(&self, mark: &TurnMark) -> Decision<()> {
        match mark.names(&self.message) {
            true => Decision::new((), TurnMark::cleared(Draft::new())),
            false => Decision::unchanged(()),
        }
    }
}

impl CoachAct for ForgetTurn {
    type Made = ();

    const CHANGES: Changes = Changes::Product;

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<()>, ReadError> {
        let mark = CoachReading::new(desk.store())?.mark()?;

        Ok(self.decision(&mark))
    }
}

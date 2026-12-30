use device_coach::changes::Changes;
use device_kit::draft::Draft;
use sync_core::json::ObjectBuilder;
use sync_replica_sqlite::function::WritingDesk;

use crate::coach::records::act::{CoachAct, Decision};
use crate::coach::records::chat::Chat;
use crate::coach::records::coach_reading::CoachReading;
use crate::errors::ReadError;

// A chat's field is opened with nothing in it: what waits for it comes to stand there.
#[derive(Clone)]
pub struct BringForward {
    chat: Chat,
}

impl BringForward {
    pub fn new(chat: Chat) -> BringForward {
        BringForward { chat }
    }
}

impl CoachAct for BringForward {
    type Made = ();

    const CHANGES: Changes = Changes::Product;

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<()>, ReadError> {
        let kept = CoachReading::new(desk.store())?.chat_row(&self.chat)?;
        if !kept.is_due() {
            return Ok(Decision::unchanged(()));
        }

        let row = kept.brought_forward().fields().map(ObjectBuilder::object);
        Ok(Decision::new(
            (),
            Draft::new().with_device_row(&self.chat.row_key(), row),
        ))
    }
}

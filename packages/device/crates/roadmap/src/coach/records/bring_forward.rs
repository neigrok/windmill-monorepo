use device_kit::draft::Draft;
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, RoadmapAct};
use crate::coach::records::chat_drafts::Chat;
use crate::coach::records::coach_reading::CoachReading;
use crate::drawn::RoadmapScope;
use crate::errors::ActError;
use crate::reading::RoadmapReading;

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

impl RoadmapAct for BringForward {
    type Made = ();

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<()>, ActError> {
        let mut reading = RoadmapReading::new(desk.store())?;
        let drafts = CoachReading::new(&mut reading).drafts(&self.chat)?;
        if !drafts.chat(self.chat.step()).is_due() {
            return Ok(Decision::new((), None));
        }

        let brought = drafts.brought_forward(self.chat.step());
        let draft = Draft::new().with_device_row(&self.chat.row_key(), brought.row());
        Ok(Decision::new((), Some((RoadmapScope::Account, draft))))
    }
}

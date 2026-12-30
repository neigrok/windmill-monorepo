use device_kit::draft::Draft;
use product_roadmap::ids::MessageId;
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, RoadmapAct};
use crate::coach::records::coach_reading::CoachReading;
use crate::coach::records::running_mark::RunningMark;
use crate::drawn::RoadmapScope;
use crate::errors::ActError;
use crate::reading::RoadmapReading;

// Lets go of the phone's row of a turn whose records are gone, as a conversation deleted on another device takes them. One that holds the rest of a write stays for the next start to finish.
#[derive(Clone)]
pub struct ForgetTurn {
    message: MessageId,
}

impl ForgetTurn {
    pub fn new(message: MessageId) -> ForgetTurn {
        ForgetTurn { message }
    }

    pub fn decision(&self, is_marked: bool) -> Decision<()> {
        let forgotten = Draft::new().with_device_row(&RunningMark::key(&self.message), None);

        Decision::new((), is_marked.then_some((RoadmapScope::Account, forgotten)))
    }
}

impl RoadmapAct for ForgetTurn {
    type Made = ();

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<()>, ActError> {
        let mut reading = RoadmapReading::new(desk.store())?;
        let row = CoachReading::new(&mut reading).row(&RunningMark::key(&self.message))?;

        let mark = row.as_ref().and_then(|row| RunningMark::from_row(self.message.clone(), row));
        let has_rest = mark.is_some_and(|mark| mark.has_rest());
        Ok(self.decision(row.is_some() && !has_rest))
    }
}

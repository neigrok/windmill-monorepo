use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, RoadmapAct};
use crate::errors::ActError;
use crate::reading::RoadmapReading;

// The next part of what an act left to write, whichever roadmap it is of. It makes known whether there was one.
pub struct WriteLeft;

impl RoadmapAct for WriteLeft {
    type Made = bool;

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<bool>, ActError> {
        let Some(mut note) = RoadmapReading::new(desk.store())?.unfinished()? else {
            return Ok(Decision::new(false, None));
        };
        let part = note.next_part();

        Ok(Decision::new(part.is_some(), part).with_note(note))
    }
}

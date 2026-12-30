use product_roadmap::ids::TreeId;
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, RoadmapAct};
use crate::errors::ActError;
use crate::reading::RoadmapReading;

// The next part of what an act left to write of a roadmap. It makes known whether there was one.
#[derive(Clone)]
pub struct WriteLeft {
    tree: TreeId,
}

impl WriteLeft {
    pub fn new(tree: TreeId) -> WriteLeft {
        WriteLeft { tree }
    }
}

impl RoadmapAct for WriteLeft {
    type Made = bool;

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<bool>, ActError> {
        let mut note = RoadmapReading::new(desk.store())?.made_note(self.tree)?;
        let part = note.next_part();

        Ok(Decision::new(part.is_some(), part).with_note(note))
    }
}

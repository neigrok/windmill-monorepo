use device_kit::draft::Draft;
use product_roadmap::ids::TreeId;
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, RoadmapAct};
use crate::drawn::RoadmapScope;
use crate::errors::ActError;
use crate::made_note::MadeNote;

// What an act left to write of a roadmap that is gone, let go of with its note.
#[derive(Clone)]
pub struct DropLeft {
    tree: TreeId,
}

impl DropLeft {
    pub fn new(tree: TreeId) -> DropLeft {
        DropLeft { tree }
    }
}

impl RoadmapAct for DropLeft {
    type Made = ();

    fn decide(self, _: &mut WritingDesk<'_, '_>) -> Result<Decision<()>, ActError> {
        let ended = Draft::new().with_device_row(&MadeNote::key(self.tree), None);

        Ok(Decision::new((), Some((RoadmapScope::Account, ended))))
    }
}

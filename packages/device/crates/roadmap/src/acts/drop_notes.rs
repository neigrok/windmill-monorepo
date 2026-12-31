use std::collections::BTreeSet;

use device_kit::draft::Draft;
use product_roadmap::ids::TreeId;
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, RoadmapAct};
use crate::drawn::RoadmapScope;
use crate::errors::ActError;
use crate::landing::LandingNote;
use crate::made_note::MadeNote;
use crate::reading::RoadmapReading;

// Lets go of what this phone noted of a roadmap that is gone: what an act left to write of it, and what of its own was still to land. No name of its steps stays behind.
#[derive(Clone)]
pub struct DropNotes {
    tree: TreeId,
}

impl DropNotes {
    pub fn new(tree: TreeId) -> DropNotes {
        DropNotes { tree }
    }

    pub fn rows(&self) -> BTreeSet<Box<str>> {
        let mut rows = BTreeSet::new();
        rows.insert(LandingNote::key(self.tree).into());
        rows.insert(MadeNote::key(self.tree).into());
        rows
    }

    pub fn decision(&self, held: &BTreeSet<Box<str>>) -> Decision<()> {
        if held.is_empty() {
            return Decision::new((), None);
        }

        let dropped = held.iter().fold(Draft::new(), |draft, row| draft.with_device_row(row, None));
        Decision::new((), Some((RoadmapScope::Account, dropped)))
    }
}

impl RoadmapAct for DropNotes {
    type Made = ();

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<()>, ActError> {
        let held = RoadmapReading::new(desk.store())?.held_rows(self.rows())?;

        Ok(self.decision(&held))
    }
}

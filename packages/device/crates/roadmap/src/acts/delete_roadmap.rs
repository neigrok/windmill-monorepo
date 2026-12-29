use std::collections::BTreeSet;

use device_kit::draft::{Draft, RecordWrite};
use product_roadmap::branches::Branches;
use product_roadmap::ids::TreeId;
use product_roadmap::records::{Life, Tree};
use sync_core::id::RecordId;
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, RoadmapAct};
use crate::drawn::{DrawnRecord, RoadmapScope};
use crate::errors::{ActError, Refusal};
use crate::landing::LandingNote;
use crate::made_note::MadeNote;
use crate::reading::RoadmapReading;
use crate::step::draft::StepDrafts;

// A roadmap's end, with every subtree under it, which waits on the phone until its Undo is gone.
#[derive(Clone)]
pub struct DeleteRoadmap {
    tree: TreeId,
}

impl DeleteRoadmap {
    pub fn new(tree: TreeId) -> DeleteRoadmap {
        DeleteRoadmap { tree }
    }

    // The phone's own rows of it and of what stands under it.
    pub fn notes(&self, trees: &[Tree]) -> BTreeSet<Box<str>> {
        let under = Branches::new(trees.iter().collect()).under(self.tree);
        let ended = [self.tree].into_iter().chain(under);

        ended
            .flat_map(|tree| {
                [
                    LandingNote::key(tree),
                    MadeNote::key(tree),
                    StepDrafts::key(tree),
                ]
            })
            .map(Into::into)
            .collect()
    }

    // The rows go at once, those of them the phone holds.
    pub fn decision(
        &self,
        trees: &[Tree],
        notes: &BTreeSet<Box<str>>,
    ) -> Result<Decision<()>, Refusal> {
        let held = trees.iter().find(|tree| tree.id() == self.tree && tree.present());
        let Some(held) = held else {
            return Ok(Decision::new((), None));
        };
        if held.parent().is_some() {
            return Err(Refusal::OwnedByStep(self.tree));
        }

        let id = RecordId::named(&self.tree.text());
        let draft = Draft::new().with(RecordWrite::delete(DrawnRecord::TREE, id)).held();
        let draft = notes.iter().fold(draft, |draft, note| draft.with_device_row(note, None));
        Ok(Decision::new((), Some((RoadmapScope::Account, draft))))
    }
}

impl RoadmapAct for DeleteRoadmap {
    type Made = ();

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<()>, ActError> {
        let mut reading = RoadmapReading::new(desk.store())?;
        let trees = reading.every_tree()?;
        let notes = reading.held_rows(self.notes(&trees))?;

        Ok(self.decision(&trees, &notes)?)
    }
}

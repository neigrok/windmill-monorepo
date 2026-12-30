use product_roadmap::ids::TreeId;
use product_roadmap::records::{Life, Tree};
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, RoadmapAct};
use crate::acts::list_draft::ListDraft;
use crate::drawn::RoadmapScope;
use crate::errors::{ActError, Refusal};
use crate::reading::RoadmapReading;
use crate::removal::RoadmapRemoval;

// A roadmap's end, with every subtree under it and all that Coach keeps about them, which waits on the phone until its Undo is gone.
#[derive(Clone)]
pub struct DeleteRoadmap {
    tree: TreeId,
}

impl DeleteRoadmap {
    pub fn new(tree: TreeId) -> DeleteRoadmap {
        DeleteRoadmap { tree }
    }

    pub fn decision(
        &self,
        trees: &[Tree],
        removal: &RoadmapRemoval,
    ) -> Result<Decision<()>, Refusal> {
        let held = trees.iter().find(|tree| tree.id() == self.tree && tree.present());
        let Some(held) = held else {
            return Ok(Decision::new((), None));
        };
        if held.parent().is_some() {
            return Err(Refusal::OwnedByStep(self.tree));
        }

        let draft = ListDraft::new().with_deleted(self.tree).into_draft();
        let draft = removal.written(draft).held();
        Ok(Decision::new((), Some((RoadmapScope::Account, draft))))
    }
}

impl RoadmapAct for DeleteRoadmap {
    type Made = ();

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<()>, ActError> {
        let mut reading = RoadmapReading::new(desk.store())?;
        let trees = reading.every_tree()?;
        let removal = RoadmapRemoval::new(&[self.tree], &trees);
        let removal = removal.read_talks(&mut reading)?.read_rows(&mut reading)?;

        Ok(self.decision(&trees, &removal)?)
    }
}

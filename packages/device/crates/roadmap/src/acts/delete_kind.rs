use device_kit::draft::{Draft, RecordWrite};
use product_roadmap::ids::{KindId, TreeId};
use product_roadmap::reads::legend::Legend;
use product_roadmap::roadmap::Roadmap;
use sync_core::id::RecordId;
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, RoadmapAct};
use crate::drawn::{DrawnRecord, RoadmapScope};
use crate::errors::{ActError, Refusal};
use crate::reading::RoadmapReading;

// A kind that steps wear stays, and one that is gone already is no matter.
#[derive(Clone)]
pub struct DeleteKind {
    tree: TreeId,
    kind: KindId,
}

impl DeleteKind {
    pub fn new(tree: TreeId, kind: KindId) -> DeleteKind {
        DeleteKind { tree, kind }
    }

    // A step may have come to wear it since it was shown.
    pub fn refuse_worn(&self, roadmap: &Roadmap) -> Result<(), Refusal> {
        let legend = Legend::new(roadmap);
        let kind = legend.kinds().iter().find(|kind| *kind.id() == self.kind);

        match kind {
            Some(kind) if legend.steps(kind.hue()) > 0 => Err(Refusal::KindWorn(self.kind.clone())),
            Some(_) | None => Ok(()),
        }
    }

    pub fn decision(&self, roadmap: &Roadmap) -> Decision<()> {
        let is_drawn = roadmap.present_kinds().iter().any(|kind| *kind.id() == self.kind);
        if !is_drawn {
            return Decision::new((), None);
        }

        let id = RecordId::named(self.kind.as_str());
        let draft = Draft::new().with(RecordWrite::delete(DrawnRecord::KIND, id));
        Decision::new((), Some((RoadmapScope::Tree(self.tree), draft)))
    }
}

impl RoadmapAct for DeleteKind {
    type Made = ();

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<()>, ActError> {
        let roadmap = RoadmapReading::new(desk.store())?.steps(self.tree)?;

        self.refuse_worn(&roadmap)?;
        Ok(self.decision(&roadmap))
    }
}

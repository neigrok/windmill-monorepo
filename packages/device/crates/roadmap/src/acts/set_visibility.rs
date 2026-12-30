use device_kit::draft::{Draft, RecordWrite};
use product_roadmap::ids::TreeId;
use product_roadmap::records::{Life, Meta, Tree, Visibility};
use sync_core::json::Json;
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, RoadmapAct};
use crate::drawn::{DrawnRecord, RoadmapScope};
use crate::errors::{ActError, Refusal};
use crate::reading::RoadmapReading;

// Whether others can open a top-level roadmap by its link, and with it all that its steps own.
#[derive(Clone)]
pub struct SetVisibility {
    tree: TreeId,
    visibility: Visibility,
}

impl SetVisibility {
    pub fn new(tree: TreeId, visibility: Visibility) -> SetVisibility {
        SetVisibility { tree, visibility }
    }

    // How far the link reaches is the account's to say, so nothing is predicted of that.
    pub fn decision(&self, trees: &[Tree], meta: Option<&Meta>) -> Result<Decision<()>, Refusal> {
        let held = trees.iter().find(|tree| tree.id() == self.tree && tree.present());
        let held = held.ok_or(Refusal::GoneRoadmap(self.tree))?;
        if held.parent().is_some() {
            return Err(Refusal::OwnedByStep(self.tree));
        }
        if meta.map_or(Visibility::Private, Meta::visibility) == self.visibility {
            return Ok(Decision::new((), None));
        }

        let visibility = Json::String(self.visibility.name().into());
        let shared = RecordWrite::new(DrawnRecord::META, DrawnRecord::META);
        let draft = Draft::new().with(shared.with_value("visibility", visibility));
        Ok(Decision::new(
            (),
            Some((RoadmapScope::Tree(self.tree), draft)),
        ))
    }
}

impl RoadmapAct for SetVisibility {
    type Made = ();

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<()>, ActError> {
        let mut reading = RoadmapReading::new(desk.store())?;
        let trees = reading.every_tree()?;
        let meta = reading.meta(self.tree)?;

        Ok(self.decision(&trees, meta.as_ref())?)
    }
}

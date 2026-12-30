use device_kit::draft::{Draft, RecordWrite};
use product_roadmap::ids::TreeId;
use product_roadmap::records::Meta;
use product_roadmap::values::TreeTitle;
use sync_core::json::Json;
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, RoadmapAct};
use crate::drawn::{DrawnRecord, RoadmapScope};
use crate::errors::ActError;
use crate::reading::RoadmapReading;

#[derive(Clone)]
pub struct RenameRoadmap {
    tree: TreeId,
    title: TreeTitle,
}

impl RenameRoadmap {
    pub fn new(tree: TreeId, title: TreeTitle) -> RenameRoadmap {
        RenameRoadmap { tree, title }
    }

    // The name it has already writes nothing.
    pub fn decision(&self, meta: Option<&Meta>) -> Decision<()> {
        if meta.map_or("", Meta::title) == self.title.as_str() {
            return Decision::new((), None);
        }

        let title = Json::String(self.title.as_str().into());
        let named = RecordWrite::new(DrawnRecord::META, DrawnRecord::META);
        let draft = Draft::new().with(named.with_value("title", title));
        Decision::new((), Some((RoadmapScope::Tree(self.tree), draft)))
    }
}

impl RoadmapAct for RenameRoadmap {
    type Made = ();

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<()>, ActError> {
        let meta = RoadmapReading::new(desk.store())?.meta(self.tree)?;

        Ok(self.decision(meta.as_ref()))
    }
}

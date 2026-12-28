use device_kit::draft::{Draft, RecordWrite};
use product_roadmap::ids::TreeId;
use product_roadmap::records::Meta;
use product_roadmap::values::GuideText;
use sync_core::json::Json;
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, RoadmapAct};
use crate::drawn::{DrawnRecord, RoadmapScope};
use crate::errors::{ActError, Refusal};
use crate::reading::RoadmapReading;
use crate::step::draft::Typed;

// What a roadmap is for, in the person's own words, which are joined with what was written elsewhere since. An empty one leaves no guide.
pub struct WriteGuide {
    tree: TreeId,
    typed: Typed,
}

impl WriteGuide {
    pub fn new(tree: TreeId, typed: Typed) -> WriteGuide {
        WriteGuide { tree, typed }
    }

    // The guide it has already writes nothing.
    pub fn decision(&self, meta: Option<&Meta>) -> Result<Decision<()>, Refusal> {
        let now = meta.map_or("", Meta::guide);
        let guide = GuideText::new(&self.typed.joined(now)).map_err(Refusal::Guide)?;
        if guide.as_str() == now {
            return Ok(Decision::new((), None));
        }

        let guide = Json::String(guide.as_str().into());
        let written = RecordWrite::new(DrawnRecord::META, DrawnRecord::META);
        let draft = Draft::new().with(written.with_value("guide", guide));
        Ok(Decision::new(
            (),
            Some((RoadmapScope::Tree(self.tree), draft)),
        ))
    }
}

impl RoadmapAct for WriteGuide {
    type Made = ();

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<()>, ActError> {
        let meta = RoadmapReading::new(desk.store())?.meta(self.tree)?;

        Ok(self.decision(meta.as_ref())?)
    }
}

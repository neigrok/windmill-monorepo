use device_kit::draft::{Draft, RecordWrite};
use product_roadmap::ids::{KindId, TreeId};
use product_roadmap::records::{Hue, Life};
use product_roadmap::roadmap::Roadmap;
use sync_core::id::RecordId;
use sync_core::json::Json;
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, RoadmapAct};
use crate::drawn::{DrawnRecord, RoadmapScope};
use crate::errors::{ActError, Refusal};
use crate::reading::RoadmapReading;

// What wears the hue that is to change: a kind with its steps, or steps whose hue no kind has claimed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wearers {
    Kind(KindId),
    StepsAlone(Hue),
}

// Another hue for all that wear one, in one gesture. The account's own command, `roadmap.recolourKind`, would reach steps this phone has not received as well, but the sync library takes no command yet that writes in other scopes. A step deleted elsewhere stays deleted.
pub struct RecolorKind {
    tree: TreeId,
    wearers: Wearers,
    hue: Hue,
}

impl RecolorKind {
    pub fn new(tree: TreeId, wearers: Wearers, hue: Hue) -> RecolorKind {
        RecolorKind { tree, wearers, hue }
    }

    pub fn decision(&self, roadmap: &Roadmap) -> Result<Decision<()>, Refusal> {
        let kinds = roadmap.present_kinds();
        let worn = match &self.wearers {
            Wearers::Kind(id) => {
                let kind = kinds.iter().find(|kind| kind.id() == id);
                kind.ok_or_else(|| Refusal::GoneKind(id.clone()))?.hue()
            }
            Wearers::StepsAlone(hue) => *hue,
        };
        if worn == self.hue {
            return Ok(Decision::new((), None));
        }
        if kinds.iter().any(|kind| kind.hue() == self.hue) {
            let hue = self.hue;
            return Err(Refusal::HueWorn { place: 0, hue });
        }

        let hue = Json::String(self.hue.name().into());
        let mut draft = Draft::new();
        if let Wearers::Kind(id) = &self.wearers {
            let kind = RecordWrite::update(DrawnRecord::KIND, RecordId::named(id.as_str()));
            draft = draft.with(kind.with_value("hue", hue.clone()));
        }
        for step in roadmap.steps().iter().filter(|step| step.present() && step.color() == worn) {
            let step = RecordWrite::update(DrawnRecord::STEP, DrawnRecord::step_id(step.id()));
            draft = draft.with(step.with_value("color", hue.clone()));
        }
        if draft.is_empty() {
            return Ok(Decision::new((), None));
        }
        Ok(Decision::new(
            (),
            Some((RoadmapScope::Tree(self.tree), draft)),
        ))
    }
}

impl RoadmapAct for RecolorKind {
    type Made = ();

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<()>, ActError> {
        let roadmap = RoadmapReading::new(desk.store())?.steps(self.tree)?;

        Ok(self.decision(&roadmap)?)
    }
}

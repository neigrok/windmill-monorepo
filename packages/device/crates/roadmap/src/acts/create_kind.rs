use device_kit::draft::Draft;
use product_roadmap::ids::{KindId, TreeId};
use product_roadmap::records::Hue;
use product_roadmap::roadmap::Roadmap;
use product_roadmap::written_plan::kinds::PlanKind;
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, IdMint, RoadmapAct};
use crate::acts::planted_kinds::PlantedKinds;
use crate::drawn::{DrawnRecord, RoadmapScope};
use crate::errors::ActError;
use crate::held_kind::KindWords;
use crate::reading::RoadmapReading;

// A kind after those the roadmap has, in a hue that none of them wears. The steps that wear the hue already are of it.
#[derive(Clone)]
pub struct CreateKind {
    tree: TreeId,
    hue: Hue,
    words: KindWords,
}

impl CreateKind {
    pub fn new(tree: TreeId, hue: Hue, words: KindWords) -> CreateKind {
        CreateKind { tree, hue, words }
    }

    pub fn decision(&self, id: KindId, roadmap: &Roadmap) -> Result<Decision<KindId>, ActError> {
        let kind = PlanKind::new(
            id.clone(),
            self.hue,
            self.words.label(),
            self.words.description(),
        );

        let made = PlantedKinds::new(&[(kind, id.clone())], roadmap)?;
        let written = (RoadmapScope::Tree(self.tree), made.written(Draft::new()));
        Ok(Decision::new(id, Some(written)))
    }
}

impl RoadmapAct for CreateKind {
    type Made = KindId;

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<KindId>, ActError> {
        let roadmap = RoadmapReading::new(desk.store())?.steps(self.tree)?;

        let mint = IdMint::new(RoadmapScope::Tree(self.tree), DrawnRecord::KIND);
        let id = mint.id(desk, |id| KindId::new(id).ok())?;
        self.decision(id, &roadmap)
    }
}

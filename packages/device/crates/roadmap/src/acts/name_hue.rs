use product_roadmap::ids::{KindId, TreeId};
use product_roadmap::records::Hue;
use product_roadmap::roadmap::Roadmap;
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, IdMint, RoadmapAct};
use crate::acts::change_kind::ChangeKind;
use crate::acts::create_kind::CreateKind;
use crate::drawn::{DrawnRecord, RoadmapScope};
use crate::errors::ActError;
use crate::held_kind::{HeldKind, KindWords};
use crate::reading::RoadmapReading;

// Words for a hue that steps wear: they make a kind of it, or go to the one that has claimed it since it was shown.
#[derive(Clone)]
pub struct NameHue {
    tree: TreeId,
    hue: Hue,
    words: KindWords,
}

impl NameHue {
    pub fn new(tree: TreeId, hue: Hue, words: KindWords) -> NameHue {
        NameHue { tree, hue, words }
    }

    pub fn decision(&self, id: KindId, roadmap: &Roadmap) -> Result<Decision<KindId>, ActError> {
        let kinds = roadmap.present_kinds();
        let Some(claimed) = kinds.iter().find(|kind| kind.hue() == self.hue) else {
            return CreateKind::new(self.tree, self.hue, self.words.clone()).decision(id, roadmap);
        };

        let id = claimed.id().clone();
        let held = HeldKind::new(id.clone(), Some((*claimed).clone()), false);
        let change = ChangeKind::new(self.tree, id.clone(), self.words.clone());
        let ((), written, _) = change.decision(&held)?.into_parts();
        Ok(Decision::new(id, written))
    }
}

impl RoadmapAct for NameHue {
    type Made = KindId;

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<KindId>, ActError> {
        let roadmap = RoadmapReading::new(desk.store())?.steps(self.tree)?;

        let mint = IdMint::new(RoadmapScope::Tree(self.tree), DrawnRecord::KIND);
        let id = mint.id(desk, |id| KindId::new(id).ok())?;
        self.decision(id, &roadmap)
    }
}

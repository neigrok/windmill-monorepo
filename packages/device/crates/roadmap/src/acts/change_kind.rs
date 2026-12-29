use device_kit::draft::Draft;
use product_roadmap::ids::{KindId, TreeId};
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, RoadmapAct};
use crate::drawn::RoadmapScope;
use crate::errors::{ActError, Refusal};
use crate::held_kind::{HeldKind, KindWords};
use crate::reading::RoadmapReading;

// What a kind is called, and what belongs to it.
#[derive(Clone)]
pub struct ChangeKind {
    tree: TreeId,
    kind: KindId,
    words: KindWords,
}

impl ChangeKind {
    pub fn new(tree: TreeId, kind: KindId, words: KindWords) -> ChangeKind {
        ChangeKind { tree, kind, words }
    }

    pub fn decision(&self, held: &HeldKind) -> Result<Decision<()>, Refusal> {
        let written = held.changed(&self.words)?;

        let written =
            written.map(|write| (RoadmapScope::Tree(self.tree), Draft::new().with(write)));
        Ok(Decision::new((), written))
    }
}

impl RoadmapAct for ChangeKind {
    type Made = ();

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<()>, ActError> {
        let held = RoadmapReading::new(desk.store())?.kind(self.tree, &self.kind)?;

        Ok(self.decision(&held)?)
    }
}

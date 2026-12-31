use device_kit::draft::Draft;
use product_roadmap::ids::{StepId, TreeId};
use product_roadmap::roadmap::Roadmap;
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, RoadmapAct};
use crate::drawn::RoadmapScope;
use crate::errors::ActError;
use crate::landing::{LandingNote, LandingOrder};
use crate::reading::RoadmapReading;

// Takes what a person was told of out of the phone's note of a roadmap, and with it all that has landed and can say nothing any more.
#[derive(Clone)]
pub struct ClearLanding {
    tree: TreeId,
    told: LandingNote,
}

impl ClearLanding {
    pub fn new(tree: TreeId, told: LandingNote) -> ClearLanding {
        ClearLanding { tree, told }
    }

    // Before all of the roadmap has come, no order says what of it has landed.
    pub fn decision(
        &self,
        roadmap: &Roadmap,
        note: LandingNote,
        order: Option<&LandingOrder>,
    ) -> Decision<()> {
        let silent = order.map(|order| note.silent(roadmap, order)).unwrap_or_default();
        let left = note.clone().without(&silent).without(&self.told);
        if left == note {
            return Decision::new((), None);
        }

        let row = (!left.is_empty()).then(|| left.row());
        let cleared = Draft::new().with_device_row(&LandingNote::key(self.tree), row);
        Decision::new((), Some((RoadmapScope::Account, cleared)))
    }
}

impl RoadmapAct for ClearLanding {
    type Made = ();

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<()>, ActError> {
        let mut reading = RoadmapReading::new(desk.store())?;
        let note = reading.note(self.tree)?;
        if note.is_empty() {
            return Ok(Decision::new((), None));
        }

        let roadmap = reading.steps(self.tree)?;
        let mut links = note.crossing(&roadmap);
        links.extend(note.links().iter().cloned());
        let steps: Vec<StepId> = note.steps().cloned().collect();
        let order = reading.landing_order(self.tree, &steps, &links)?;

        Ok(self.decision(&roadmap, note, order.as_ref()))
    }
}

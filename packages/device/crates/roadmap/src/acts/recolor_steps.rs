use device_kit::draft::Draft;
use product_roadmap::ids::{StepId, TreeId};
use product_roadmap::records::{Hue, Life, Step};
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, RoadmapAct};
use crate::drawn::{DrawnRecord, RoadmapScope};
use crate::errors::ActError;
use crate::reading::RoadmapReading;
use crate::words::StepWords;

// One hue for several steps, all at once. One deleted since they were chosen stays deleted.
#[derive(Clone)]
pub struct RecolorSteps {
    tree: TreeId,
    steps: Vec<StepId>,
    words: StepWords,
}

impl RecolorSteps {
    pub fn new(tree: TreeId, steps: Vec<StepId>, hue: Hue) -> RecolorSteps {
        RecolorSteps {
            tree,
            steps,
            words: StepWords::default().with_color(hue),
        }
    }

    pub fn decision(&self, held: &[Step]) -> Decision<()> {
        let mut draft = Draft::new();
        let mut is_changed = false;
        for step in held.iter().filter(|step| step.present()) {
            for (field, value) in self.words.changes(Some(step)) {
                is_changed = true;
                draft = draft.with(DrawnRecord::revival(step.id()).with_value(field, value));
            }
        }

        let written = is_changed.then_some((RoadmapScope::Tree(self.tree), draft));
        Decision::new((), written)
    }
}

impl RoadmapAct for RecolorSteps {
    type Made = ();

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<()>, ActError> {
        let held = RoadmapReading::new(desk.store())?.named_steps(self.tree, &self.steps)?;

        Ok(self.decision(&held))
    }
}

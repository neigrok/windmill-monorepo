use device_kit::draft::{Draft, RecordWrite};
use product_roadmap::ids::{StepId, TreeId};
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, RoadmapAct};
use crate::drawn::{DrawnRecord, RoadmapScope};
use crate::errors::ActError;
use crate::held_step::HeldStep;
use crate::reading::RoadmapReading;

// A step's end, which waits on the phone until its Undo is gone. Its links stay, and what followed it follows through it.
pub struct DeleteStep {
    tree: TreeId,
    step: StepId,
}

impl DeleteStep {
    pub fn new(tree: TreeId, step: StepId) -> DeleteStep {
        DeleteStep { tree, step }
    }

    pub fn decision(&self, held: &HeldStep) -> Decision<()> {
        if !held.is_present() {
            return Decision::new((), None);
        }

        let step = DrawnRecord::step_id(&self.step);
        let draft = Draft::new().with(RecordWrite::delete(DrawnRecord::STEP, step)).held();
        Decision::new((), Some((RoadmapScope::Tree(self.tree), draft)))
    }
}

impl RoadmapAct for DeleteStep {
    type Made = ();

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<()>, ActError> {
        let held = RoadmapReading::new(desk.store())?.step(self.tree, &self.step)?;

        Ok(self.decision(&held))
    }
}

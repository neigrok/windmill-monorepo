use device_kit::draft::{Draft, RecordWrite};
use product_roadmap::ids::{StepId, TreeId};
use product_roadmap::reads::effects::Effects;
use product_roadmap::reads::graph::FollowGraph;
use product_roadmap::roadmap::Roadmap;
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, RoadmapAct};
use crate::drawn::{DrawnRecord, RoadmapScope};
use crate::errors::{ActError, Refusal};
use crate::reading::RoadmapReading;

// The end of one step or of several, all at once, which waits on the phone until its Undo is gone. Their links stay, and what followed them follows through them.
pub struct DeleteSteps {
    tree: TreeId,
    steps: Vec<StepId>,
}

impl DeleteSteps {
    pub fn new(tree: TreeId, steps: Vec<StepId>) -> DeleteSteps {
        DeleteSteps { tree, steps }
    }

    // A roadmap keeps a step that follows nothing, or there is nowhere to begin.
    pub fn refuse_last_start(&self, roadmap: &Roadmap) -> Result<(), Refusal> {
        let graph = FollowGraph::new(roadmap, &[]);

        match Effects::new(&graph, &self.steps).takes_every_start() {
            true => Err(Refusal::KeepsStart),
            false => Ok(()),
        }
    }

    pub fn decision(&self, roadmap: &Roadmap) -> Decision<()> {
        let chosen = roadmap.steps().iter().map(|step| step.id());
        let chosen = chosen.filter(|step| roadmap.has_step(step) && self.steps.contains(step));
        let deletes: Vec<RecordWrite> = chosen
            .map(|step| RecordWrite::delete(DrawnRecord::STEP, DrawnRecord::step_id(step)))
            .collect();
        if deletes.is_empty() {
            return Decision::new((), None);
        }

        let draft = deletes.into_iter().fold(Draft::new(), Draft::with).held();
        Decision::new((), Some((RoadmapScope::Tree(self.tree), draft)))
    }
}

impl RoadmapAct for DeleteSteps {
    type Made = ();

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<()>, ActError> {
        let roadmap = RoadmapReading::new(desk.store())?.steps(self.tree)?;
        self.refuse_last_start(&roadmap)?;

        Ok(self.decision(&roadmap))
    }
}

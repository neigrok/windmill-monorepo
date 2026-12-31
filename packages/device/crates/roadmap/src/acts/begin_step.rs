use product_roadmap::ids::{StepId, TreeId};
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, IdMint, RoadmapAct};
use crate::drawn::{DrawnRecord, RoadmapScope};
use crate::errors::ActError;
use crate::reading::RoadmapReading;
use crate::step::new_step::NewStep;
use crate::step::typed_step::TypedStep;

// The step that a person begins to make: the one they left half made on this phone, or a new one with an id of its own, so that made twice it is made once. Nothing is written yet.
#[derive(Clone)]
pub struct BeginStep {
    tree: TreeId,
    name: String,
    after: Option<StepId>,
}

impl BeginStep {
    // The name is what was looked for and not found, and the step after which it comes is the one whose menu asked for it.
    pub fn new(tree: TreeId, name: String, after: Option<StepId>) -> BeginStep {
        BeginStep { tree, name, after }
    }
}

impl RoadmapAct for BeginStep {
    type Made = TypedStep;

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<TypedStep>, ActError> {
        let mut reading = RoadmapReading::new(desk.store())?;
        let half_made = reading.drafts(self.tree)?.half_made().and_then(TypedStep::from_draft);
        let roadmap = reading.steps(self.tree)?;

        let typed = match half_made {
            Some(half_made) => half_made,
            None => {
                let mint = IdMint::new(RoadmapScope::Tree(self.tree), DrawnRecord::STEP);
                let step = NewStep::new(mint.id(desk, |id| StepId::new(id).ok())?);
                TypedStep::new(step, String::new(), String::new())
            }
        };
        Ok(Decision::new(
            typed.begun(&self.name, self.after, &roadmap),
            None,
        ))
    }
}

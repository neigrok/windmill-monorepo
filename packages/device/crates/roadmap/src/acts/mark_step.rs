use device_kit::draft::{Draft, RecordWrite};
use product_roadmap::ids::{StepId, TreeId};
use product_roadmap::records::{Life, Mark, MarkStatus, Pointer};
use sync_core::json::ObjectBuilder;
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, RoadmapAct};
use crate::drawn::{DrawnRecord, RoadmapScope};
use crate::errors::{ActError, Refusal};
use crate::held_step::HeldStep;
use crate::reading::RoadmapReading;

// What a person says of a step they did, or did not. Done before what it follows, it is so by their word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepMark {
    Complete { out_of_order: bool },
    Reset,
}

pub struct MarkStep {
    tree: TreeId,
    step: StepId,
    mark: StepMark,
}

impl MarkStep {
    pub fn new(tree: TreeId, step: StepId, mark: StepMark) -> MarkStep {
        MarkStep { tree, step, mark }
    }

    // A step that opens a roadmap is as complete as that one is, and one whose roadmap is gone keeps the mark it has: neither takes a mark.
    pub fn decision(
        &self,
        held: &HeldStep,
        mark: Option<&Mark>,
        pointer: Option<&Pointer>,
    ) -> Result<Decision<()>, Refusal> {
        held.refuse_unknown()?;
        let owns_roadmap = held.step().is_some_and(|step| step.branch().is_some());
        if owns_roadmap || pointer.is_some_and(Life::present) {
            return Err(Refusal::OpensRoadmap(self.step.clone()));
        }

        let (status, out_of_order) = match self.mark {
            StepMark::Complete { out_of_order } => (MarkStatus::Complete, out_of_order),
            StepMark::Reset => (MarkStatus::Unmarked, false),
        };
        let held_mark = mark.map_or((MarkStatus::Unmarked, false), |mark| {
            (mark.status(), mark.out_of_order())
        });
        if held_mark == (status, out_of_order) {
            return Ok(Decision::new((), None));
        }

        let mark =
            ObjectBuilder::new().str("status", status.name()).bool("outOfOrder", out_of_order);
        let write = RecordWrite::new(DrawnRecord::MARK, self.step.as_str());
        let draft = Draft::new().with(write.with_value("mark", mark.object()));
        Ok(Decision::new(
            (),
            Some((RoadmapScope::Overlay(self.tree), draft)),
        ))
    }
}

impl RoadmapAct for MarkStep {
    type Made = ();

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<()>, ActError> {
        let mut reading = RoadmapReading::new(desk.store())?;
        let held = reading.step(self.tree, &self.step)?;
        let (mark, pointer) = reading.overlay(self.tree, &self.step)?;

        Ok(self.decision(&held, mark.as_ref(), pointer.as_ref())?)
    }
}

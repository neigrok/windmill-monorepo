use std::collections::BTreeSet;

use device_kit::draft::{Draft, RecordWrite};
use product_roadmap::account::Account;
use product_roadmap::ids::{StepId, TreeId};
use product_roadmap::reads::leads_back::BarredRoadmaps;
use product_roadmap::records::{Life, Pointer};
use sync_core::json::Json;
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, RoadmapAct};
use crate::drawn::{DrawnRecord, RoadmapScope};
use crate::errors::{ActError, Refusal};
use crate::held_step::HeldStep;
use crate::reading::RoadmapReading;

// Lets a step open another of the person's roadmaps, or none. Its mark stays beside it, and counts again once it opens none.
#[derive(Clone)]
pub struct PointStep {
    tree: TreeId,
    step: StepId,
    opens: Option<TreeId>,
}

impl PointStep {
    pub fn new(tree: TreeId, step: StepId, opens: Option<TreeId>) -> PointStep {
        PointStep { tree, step, opens }
    }

    // A roadmap that leads back to the one the step stands in would never be done, nor would that one.
    pub fn refuse_target(&self, account: &Account) -> Result<(), Refusal> {
        let Some(opens) = self.opens else {
            return Ok(());
        };
        if !account.standing(opens).stands() {
            return Err(Refusal::GoneRoadmap(opens));
        }

        match BarredRoadmaps::new(account, self.tree).reason(opens) {
            Some(reason) => Err(Refusal::LeadsBack {
                tree: opens,
                reason,
            }),
            None => Ok(()),
        }
    }

    pub fn decision(
        &self,
        held: &HeldStep,
        pointer: Option<&Pointer>,
    ) -> Result<Decision<()>, Refusal> {
        held.refuse_unknown()?;
        if held.step().is_some_and(|step| step.branch().is_some()) {
            return Err(Refusal::OpensRoadmap(self.step.clone()));
        }

        let opened = pointer.filter(|pointer| pointer.present()).map(Pointer::opens);
        if opened == self.opens {
            return Ok(Decision::new((), None));
        }

        Ok(Decision::new((), Some(self.written())))
    }

    // It stands beside the step, in the person's own part of the roadmap.
    pub fn written(&self) -> (RoadmapScope, Draft) {
        let id = DrawnRecord::step_id(&self.step);
        let draft = match self.opens {
            Some(opens) => {
                let put = RecordWrite::put(DrawnRecord::POINTER, id.clone(), true);
                Draft::new()
                    .retiring(DrawnRecord::POINTER, &id)
                    .with(put.with_value("opens", Json::String(opens.text().as_str().into())))
            }
            None => Draft::new().with(RecordWrite::put(DrawnRecord::POINTER, id, false)),
        };

        (RoadmapScope::Overlay(self.tree), draft)
    }
}

impl RoadmapAct for PointStep {
    type Made = ();

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<()>, ActError> {
        let mut reading = RoadmapReading::new(desk.store())?;
        let held = reading.step(self.tree, &self.step)?;
        let (_, pointer) = reading.overlay(self.tree, &self.step)?;
        if self.opens.is_some() {
            let opening: BTreeSet<TreeId> = self.opens.into_iter().collect();
            self.refuse_target(&reading.around(self.tree, &opening)?)?;
        }

        Ok(self.decision(&held, pointer.as_ref())?)
    }
}

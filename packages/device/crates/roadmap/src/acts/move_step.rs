use product_roadmap::ids::{StepId, TreeId};
use product_roadmap::records::{Life, Step};
use sync_core::json::Json;
use sync_core::order_key::{DrawnList, ListMember, OrderKey, StoredList};
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, RoadmapAct};
use crate::drawn::DrawnRecord;
use crate::errors::{ActError, Refusal};
use crate::held_step::HeldStep;
use crate::reading::RoadmapReading;

// A step dropped below another of the steps drawn beside it, or above them all.
#[derive(Clone)]
pub struct MoveStep {
    tree: TreeId,
    step: StepId,
    below: Option<StepId>,
    siblings: Vec<StepId>,
}

impl MoveStep {
    pub fn new(
        tree: TreeId,
        step: StepId,
        below: Option<StepId>,
        siblings: Vec<StepId>,
    ) -> MoveStep {
        MoveStep {
            tree,
            step,
            below,
            siblings,
        }
    }

    // One without a key that orders it stands nowhere, and nothing is dropped below it. A drop where the step stands already writes nothing.
    pub fn decision(&self, held: HeldStep, siblings: &[Step]) -> Result<Decision<()>, Refusal> {
        held.refuse_unknown()?;

        let others = siblings.iter().filter(|step| step.present() && *step.id() != self.step);
        let key = |step: &Step| step.ord().and_then(|ord| OrderKey::new(ord.as_str()).ok());
        let mut placed: Vec<&Step> = others.filter(|step| key(step).is_some()).collect();
        let is_placed = |below: &StepId| placed.iter().any(|step| step.id() == below);
        if let Some(below) = self.below.as_ref().filter(|below| !is_placed(below)) {
            return Err(Refusal::Gone(below.clone()));
        }

        let members = placed
            .iter()
            .filter_map(|step| Some(ListMember::new(DrawnRecord::step_id(step.id()), key(step)?)));
        let members: Vec<ListMember> = members.collect();

        placed.extend(held.step().filter(|step| key(step).is_some()));
        order::sort_by(&mut placed, |one, other| {
            one.authored_order().cmp(&other.authored_order())
        });
        if let Some(place) = placed.iter().position(|step| *step.id() == self.step) {
            let above = place.checked_sub(1).and_then(|above| placed.get(above));
            if above.map(|above| above.id()) == self.below.as_ref() {
                return Ok(Decision::new((), None));
            }
        }

        let anchor = self.below.as_ref().map(DrawnRecord::step_id);
        let dropped = OrderKey::dropped(
            &StoredList::new(members.clone()),
            &DrawnList::new(members),
            &DrawnRecord::step_id(&self.step),
            anchor.as_ref(),
        );
        let Ok(ord) = dropped else {
            unreachable!("a step is dropped below one that has a key, under the next key above it");
        };

        let moved = held.revival().with_value("ord", Json::String(ord.as_str().into()));
        Ok(Decision::new((), Some(held.draft(moved))))
    }
}

impl RoadmapAct for MoveStep {
    type Made = ();

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<()>, ActError> {
        let mut reading = RoadmapReading::new(desk.store())?;
        let held = reading.step(self.tree, &self.step)?;
        let siblings = reading.named_steps(self.tree, &self.siblings)?;

        Ok(self.decision(held, &siblings)?)
    }
}

#[cfg(test)]
mod tests {
    use product_roadmap::ids::FracKey;
    use product_roadmap::time::RecordStamp;

    use super::*;
    use crate::landing::LandingNote;

    #[test]
    fn a_step_is_dropped_only_among_steps_that_stand() {
        let tree = TreeId::new("t_000000000000000a").unwrap();
        let id = |id: &str| StepId::new(id).unwrap();
        let step = |name: &str, ord: &str| {
            Step::new(id(name), RecordStamp::Unstamped).with_ord(FracKey::new(ord))
        };
        let siblings = vec![
            step("last", "a3"),
            step("first", "a1"),
            step("deleted", "a2").with_present(false),
        ];
        let dropped = |moved: &str, drawn: Option<Step>, below: Option<&str>| {
            let held = HeldStep::new(tree, id(moved), drawn, false, LandingNote::default());
            let act = MoveStep::new(tree, id(moved), below.map(id), vec![]);
            act.decision(held, &siblings).map(|decision| decision.into_parts().1.is_some())
        };

        let last = Some(step("last", "a3"));
        let first = Some(step("first", "a1"));
        assert_eq!(dropped("last", last.clone(), Some("first")), Ok(false));
        assert_eq!(dropped("last", last.clone(), None), Ok(true));
        assert_eq!(dropped("first", first, None), Ok(false));

        let deleted = Err(Refusal::Gone(id("deleted")));
        assert_eq!(dropped("last", last, Some("deleted")), deleted);
        let missing = Err(Refusal::Gone(id("missing")));
        assert_eq!(dropped("missing", None, None), missing);
    }
}

use std::collections::BTreeSet;

use device_kit::draft::{Draft, RecordWrite};
use product_roadmap::ids::{StepId, TreeId};
use product_roadmap::reads::effects::Effects;
use product_roadmap::reads::graph::FollowGraph;
use product_roadmap::records::Tree;
use product_roadmap::roadmap::Roadmap;
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, RoadmapAct};
use crate::acts::delete_roadmap::DeleteRoadmap;
use crate::drawn::{DrawnRecord, RoadmapScope};
use crate::errors::{ActError, Refusal};
use crate::reading::RoadmapReading;
use crate::step::draft::StepDrafts;

// The end of one step or of several, all at once, which waits on the phone until its Undo is gone. Their links stay, and what followed them follows through them.
#[derive(Clone)]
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

    // The phone's own rows of every roadmap that goes with one of them.
    pub fn notes(&self, trees: &[Tree]) -> BTreeSet<Box<str>> {
        let owned = trees.iter().filter(|tree| {
            let place = tree.parent();
            place
                .is_some_and(|place| place.tree() == self.tree && self.steps.contains(place.step()))
        });

        owned.flat_map(|tree| DeleteRoadmap::new(tree.id()).notes(trees)).collect()
    }

    // What nobody saved of a step goes with it, and so do the rows named, those the phone holds.
    pub fn decision(
        &self,
        roadmap: &Roadmap,
        drafts: &StepDrafts,
        notes: &BTreeSet<Box<str>>,
    ) -> Decision<()> {
        let chosen = roadmap.steps().iter().map(|step| step.id());
        let chosen = chosen.filter(|step| roadmap.has_step(step) && self.steps.contains(step));
        let deletes: Vec<RecordWrite> = chosen
            .map(|step| RecordWrite::delete(DrawnRecord::STEP, DrawnRecord::step_id(step)))
            .collect();
        if deletes.is_empty() {
            return Decision::new((), None);
        }

        let draft = deletes.into_iter().fold(Draft::new(), Draft::with).held();
        let draft = notes.iter().fold(draft, |draft, note| draft.with_device_row(note, None));
        let left = drafts.clone().without_steps(&self.steps);
        let draft = if left == *drafts {
            draft
        } else {
            draft.with_device_row(&StepDrafts::key(self.tree), left.row())
        };
        Decision::new((), Some((RoadmapScope::Tree(self.tree), draft)))
    }
}

impl RoadmapAct for DeleteSteps {
    type Made = ();

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<()>, ActError> {
        let mut reading = RoadmapReading::new(desk.store())?;
        let roadmap = reading.steps(self.tree)?;
        self.refuse_last_start(&roadmap)?;

        let drafts = reading.drafts(self.tree)?;
        let trees = reading.every_tree()?;
        let notes = reading.held_rows(self.notes(&trees))?;
        Ok(self.decision(&roadmap, &drafts, &notes))
    }
}

#[cfg(test)]
mod tests {
    use product_roadmap::records::Parent;

    use super::*;

    #[test]
    fn the_phones_rows_of_a_roadmap_go_with_the_step_that_owns_it() {
        let tree = |id: &str| TreeId::new(id).unwrap();
        let home = tree("t_000000000000000a");
        let under = tree("t_000000000000000b");
        let owned = |id: TreeId, place: TreeId, step: &str| {
            let place = Parent::new(place, StepId::new(step).unwrap());
            Tree::new(id, Some(place))
        };
        let trees = [
            Tree::new(home, None),
            owned(under, home, "big"),
            owned(tree("t_000000000000000c"), under, "inner"),
            owned(tree("t_000000000000000d"), home, "small"),
        ];

        let act = DeleteSteps::new(home, vec![StepId::new("big").unwrap()]);
        let notes = act.notes(&trees);
        let drafts: Vec<&str> =
            notes.iter().map(|key| &**key).filter(|key| key.starts_with("stepDrafts")).collect();

        assert_eq!(
            drafts,
            [
                "stepDrafts:t_000000000000000b",
                "stepDrafts:t_000000000000000c"
            ]
        );
    }
}

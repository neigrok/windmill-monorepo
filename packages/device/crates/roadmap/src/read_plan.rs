use std::collections::BTreeSet;

use product_roadmap::ids::{KindId, StepId, TreeId};
use product_roadmap::reads::effects::Effects;
use product_roadmap::reads::graph::{FollowGraph, StepState};
use product_roadmap::reads::legend::Legend;
use product_roadmap::records::{Hue, Kind, Step};
use product_roadmap::roadmap::Roadmap;
use product_roadmap::written_plan::imported::{Graft, Planting};
use product_roadmap::written_plan::kinds::{PlanKind, PlanUse};
use product_roadmap::written_plan::plan::WrittenPlan;

// How much a text was read as. A note is a line that nothing else fitted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlanCounts {
    pub steps: usize,
    pub branches: usize,
    pub done: usize,
    pub notes: usize,
}

// A step that is read and not yet written, and where it will land.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LandingStep {
    label: String,
    hue: Hue,
    state: StepState,
}

impl LandingStep {
    // Each step of a graft as it lands over the roadmap of the graph.
    fn all(graft: &Graft, graph: &FollowGraph<'_>) -> Vec<LandingStep> {
        let Ok(states) = Effects::new(graph, &[]).landing(graft) else {
            unreachable!("each step brought has a key that no other step has");
        };

        let steps = graft.steps().iter().zip(states).map(|(step, state)| LandingStep {
            label: step.label().to_owned(),
            hue: step.hue(),
            state,
        });
        steps.collect()
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn hue(&self) -> Hue {
        self.hue
    }

    pub fn state(&self) -> StepState {
        self.state
    }
}

// A copied plan or a file, read back before a roadmap is made of it. An empty text is a roadmap of one step, which has its name.
pub struct ReadPlan {
    plan: WrittenPlan,
    landing: Vec<LandingStep>,
}

impl ReadPlan {
    // The most of a file that is read: the steps a roadmap may hold fit in it many times over.
    pub const MAX_BYTES: usize = 2_000_000;

    // A file may begin with the mark of its byte order, which is no part of its first line.
    pub fn new(text: &str) -> ReadPlan {
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let plan = WrittenPlan::new(text, PlanKind::genesis(), PlanUse::Planted);

        let planting = Planting::new(plan.title().to_owned(), None, plan.steps().to_vec());
        let graft = Graft::new(plan.steps().to_vec(), planting.links(), None);
        let nowhere = Roadmap::empty(TreeId::derived(0));
        let landing = LandingStep::all(&graft, &FollowGraph::new(&nowhere, &[]));

        ReadPlan { plan, landing }
    }

    // Empty where the plan has no name of its own.
    pub fn title(&self) -> &str {
        self.plan.title()
    }

    pub fn counts(&self) -> PlanCounts {
        PlanCounts {
            steps: self.plan.steps().len(),
            branches: self.plan.branches(),
            done: self.plan.done(),
            notes: self.plan.notes(),
        }
    }

    pub fn is_named(&self, typed_name: &str) -> bool {
        self.planting(typed_name).is_some()
    }

    // None while neither the person nor the plan names it.
    pub fn planting(&self, typed_name: &str) -> Option<Planting> {
        Planting::planned(&self.plan, typed_name)
    }

    // What there is of the steps asked for, under the name typed so far, which the very first one may take.
    pub fn window(&self, typed_name: &str, first: usize, count: usize) -> Vec<LandingStep> {
        let asked = self.landing.iter().skip(first).take(count);
        let mut steps: Vec<LandingStep> = asked.cloned().collect();
        if first > 0 {
            return steps;
        }

        let planting = self.planting(typed_name);
        let named = planting.as_ref().and_then(|planting| planting.steps().first());
        if let Some((step, named)) = steps.first_mut().zip(named) {
            step.label = named.label().to_owned();
        }
        steps
    }
}

// Copied steps read into a roadmap that stands, before they are added.
pub struct PastedSteps {
    tree: TreeId,
    counts: PlanCounts,
    graft: Graft,
    landing: Vec<LandingStep>,
}

impl PastedSteps {
    pub fn new(text: &str, graph: &FollowGraph<'_>) -> Option<PastedSteps> {
        let roadmap = graph.roadmap();
        let legend = PastedSteps::legend(roadmap);
        let plan = WrittenPlan::new(text, legend.clone(), PlanUse::Pasted);

        let under = Effects::new(graph, &[]).starting().first().copied().cloned();
        let held: BTreeSet<StepId> = roadmap.steps().iter().map(Step::id).cloned().collect();
        let graft = Graft::pasted(&plan, under, &held, &legend)?;

        let landing = LandingStep::all(&graft, graph);
        let counts = PlanCounts {
            steps: landing.len(),
            branches: plan.branches(),
            done: graft.steps().iter().filter(|step| step.is_done()).count(),
            notes: plan.notes(),
        };
        Some(PastedSteps {
            tree: roadmap.tree(),
            counts,
            graft,
            landing,
        })
    }

    // The kinds a heading may name. A hue that steps wear and no kind has claimed is one too, so that no kind is added over it.
    fn legend(roadmap: &Roadmap) -> Vec<PlanKind> {
        let legend = Legend::new(roadmap);
        let shown = legend.shown().into_iter().map(|entry| {
            let hue = entry.hue();
            let owner = legend.owner(hue);
            let id =
                entry.kind().cloned().or_else(|| KindId::new(&format!("hue:{}", hue.name())).ok());
            let Some(id) = id else {
                unreachable!("a hue's name holds the kind id caps");
            };
            let label = owner.map_or("", Kind::label);
            PlanKind::new(id, hue, label, owner.map_or("", Kind::description))
        });

        shown.collect()
    }

    pub fn tree(&self) -> TreeId {
        self.tree
    }

    pub fn counts(&self) -> PlanCounts {
        self.counts
    }

    pub fn graft(&self) -> &Graft {
        &self.graft
    }

    pub fn landing(&self) -> &[LandingStep] {
        &self.landing
    }
}

#[cfg(test)]
mod tests {
    use product_roadmap::time::RecordStamp;
    use product_roadmap::written_plan::plan::PlanStep;

    use super::*;

    fn told(steps: &[LandingStep]) -> Vec<(&str, StepState)> {
        steps.iter().map(|step| (step.label(), step.state())).collect()
    }

    #[test]
    fn a_plan_is_read_back_under_the_name_typed_so_far() {
        let named = ReadPlan::new("\u{feff}# Original roadmap\n\n- [x] Big task\n- Small task\n");
        let counts = PlanCounts {
            steps: 3,
            branches: 0,
            done: 1,
            notes: 0,
        };
        assert_eq!(
            (named.title(), named.counts()),
            ("Original roadmap", counts)
        );
        assert!(named.is_named(" "));

        let expected = [
            ("Original roadmap", StepState::Available),
            ("Big task", StepState::Complete),
        ];
        assert_eq!(told(&named.window("", 0, 2)), expected);
        let first = named.window(" Renamed ", 0, 1);
        assert_eq!(told(&first), [("Renamed", StepState::Available)]);

        let rest = named.window(" Renamed ", 1, 6);
        let expected = [
            ("Big task", StepState::Complete),
            ("Small task", StepState::Locked),
        ];
        assert_eq!(told(&rest), expected);

        let nameless = ReadPlan::new("");
        assert!(!nameless.is_named(" ") && nameless.is_named("Second roadmap"));
        let only = nameless.window("Second roadmap", 0, 6);
        assert_eq!(told(&only), [("Second roadmap", StepState::Available)]);
    }

    #[test]
    fn pasted_steps_land_by_the_marks_of_the_roadmap_they_come_into() {
        let start = Step::new(StepId::new("start").unwrap(), RecordStamp::Unstamped);
        let start = start.with_label("Big task".to_owned()).with_color(Hue::Sky);
        let tree = TreeId::derived(1);
        let roadmap =
            Roadmap::new(tree, None, vec![start], vec![], vec![], vec![], vec![]).unwrap();
        let states = |completed: &[&Step]| -> Vec<StepState> {
            let graph = FollowGraph::new(&roadmap, completed);
            let pasted = PastedSteps::new("- Start\n- Last task\n", &graph).unwrap();
            assert_eq!(pasted.graft().under(), Some(roadmap.steps()[0].id()));
            pasted.landing().iter().map(LandingStep::state).collect()
        };

        let [locked, available] = [StepState::Locked, StepState::Available];
        assert_eq!(states(&[]), [locked, locked]);
        assert_eq!(states(&[&roadmap.steps()[0]]), [available, available]);

        // A step pasted under the name of one that stands is another step, and the hue it has not claimed is kept.
        let graph = FollowGraph::new(&roadmap, &[]);
        let pasted = PastedSteps::new("## New kind\n\n- Start\n", &graph).unwrap();
        let keys: Vec<&StepId> = pasted.graft().steps().iter().map(PlanStep::key).collect();
        assert!(!keys.contains(&roadmap.steps()[0].id()));
        assert!(pasted.graft().kinds().iter().all(|kind| kind.hue() != Hue::Sky));
        assert!(PastedSteps::new(" \n", &graph).is_none());
    }
}

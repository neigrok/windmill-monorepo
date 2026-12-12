use std::collections::{BTreeMap, BTreeSet};

use crate::changes::{Change, Changes};
use crate::errors::RoadmapError;
use crate::ids::{KindId, StepId, TreeId};
use crate::records::{Edge, Kind, Life, Mark, Meta, Pointer, Step};

pub struct Roadmap {
    tree: TreeId,
    meta: Option<Meta>,
    steps: Vec<Step>,
    step_positions: BTreeMap<StepId, usize>,
    edges: Vec<Edge>,
    kinds: Vec<Kind>,
    marks: BTreeMap<StepId, Mark>,
    pointers: BTreeMap<StepId, Pointer>,
}

impl Roadmap {
    pub fn new(
        tree: TreeId,
        meta: Option<Meta>,
        mut steps: Vec<Step>,
        mut edges: Vec<Edge>,
        mut kinds: Vec<Kind>,
        marks: Vec<Mark>,
        pointers: Vec<Pointer>,
    ) -> Result<Roadmap, RoadmapError> {
        steps.sort_by(|first, second| {
            (first.ord(), first.born(), first.id()).cmp(&(second.ord(), second.born(), second.id()))
        });
        let mut step_positions = BTreeMap::new();
        for (position, step) in steps.iter().enumerate() {
            if step_positions.insert(step.id().clone(), position).is_some() {
                return Err(RoadmapError::DuplicateStep(step.id().clone()));
            }
        }

        edges
            .sort_by(|first, second| (first.from(), first.to()).cmp(&(second.from(), second.to())));
        let mut linked = BTreeSet::new();
        for edge in &edges {
            if !linked.insert((edge.from(), edge.to())) {
                return Err(RoadmapError::DuplicateEdge {
                    from: edge.from().clone(),
                    to: edge.to().clone(),
                });
            }
        }

        kinds.sort_by(|first, second| {
            (first.ord(), first.born(), first.id()).cmp(&(second.ord(), second.born(), second.id()))
        });
        let mut kind_ids = BTreeSet::new();
        for kind in &kinds {
            if !kind_ids.insert(kind.id()) {
                return Err(RoadmapError::DuplicateKind(kind.id().clone()));
            }
        }

        let mut marks_by_step = BTreeMap::new();
        for mark in marks {
            let step = mark.step().clone();
            if marks_by_step.insert(step.clone(), mark).is_some() {
                return Err(RoadmapError::DuplicateMark(step));
            }
        }

        let mut pointers_by_step = BTreeMap::new();
        for pointer in pointers {
            let step = pointer.step().clone();
            if pointers_by_step.insert(step.clone(), pointer).is_some() {
                return Err(RoadmapError::DuplicatePointer(step));
            }
        }

        Ok(Roadmap {
            tree,
            meta,
            steps,
            step_positions,
            edges,
            kinds,
            marks: marks_by_step,
            pointers: pointers_by_step,
        })
    }

    pub fn with_changes(self, changes: &Changes) -> Roadmap {
        let tree = self.tree;
        let mut meta = self.meta;
        let mut step_lives: BTreeMap<&StepId, bool> = BTreeMap::new();
        let mut kind_lives: BTreeMap<&KindId, bool> = BTreeMap::new();

        for change in changes.changes() {
            match change {
                Change::ReachWritten {
                    tree: target,
                    reach,
                } if *target == tree => {
                    meta = meta.map(|meta| meta.with_reach(*reach));
                }
                Change::GuideOwned { tree: target } if *target == tree => {
                    meta = meta.map(Meta::with_guide_owned);
                }
                Change::StepRevived { tree: target, step } if *target == tree => {
                    step_lives.insert(step, true);
                }
                Change::StepEnded { tree: target, step } if *target == tree => {
                    step_lives.insert(step, false);
                }
                Change::KindRevived { tree: target, kind } if *target == tree => {
                    kind_lives.insert(kind, true);
                }
                Change::ReachWritten { .. }
                | Change::GuideOwned { .. }
                | Change::StepRevived { .. }
                | Change::StepEnded { .. }
                | Change::KindRevived { .. }
                | Change::SubtreeEnded { .. }
                | Change::ThreadEnded { .. }
                | Change::MessageEnded { .. }
                | Change::ProposalEnded { .. }
                | Change::WriteFateEnded { .. } => {}
            }
        }

        let steps = self
            .steps
            .into_iter()
            .map(|step| match step_lives.get(step.id()) {
                Some(&present) => step.with_present(present),
                None => step,
            })
            .collect();
        let kinds = self
            .kinds
            .into_iter()
            .map(|kind| match kind_lives.get(kind.id()) {
                Some(&present) => kind.with_present(present),
                None => kind,
            })
            .collect();

        Roadmap {
            meta,
            steps,
            kinds,
            ..self
        }
    }

    pub fn tree(&self) -> TreeId {
        self.tree
    }

    pub fn meta(&self) -> Option<&Meta> {
        self.meta.as_ref()
    }

    pub fn steps(&self) -> &[Step] {
        &self.steps
    }

    pub fn edges(&self) -> &[Edge] {
        &self.edges
    }

    pub fn kinds(&self) -> &[Kind] {
        &self.kinds
    }

    pub fn step(&self, id: &StepId) -> Option<&Step> {
        let position = self.step_positions.get(id)?;

        self.steps.get(*position)
    }

    pub fn kind(&self, id: &KindId) -> Option<&Kind> {
        self.kinds.iter().find(|kind| kind.id() == id)
    }

    pub fn mark(&self, step: &StepId) -> Option<&Mark> {
        self.marks.get(step)
    }

    pub fn pointer(&self, step: &StepId) -> Option<&Pointer> {
        self.pointers.get(step)
    }

    pub fn marks(&self) -> Vec<&Mark> {
        self.marks.values().collect()
    }

    pub fn pointers(&self) -> Vec<&Pointer> {
        self.pointers.values().collect()
    }

    pub fn completed_by_own_marks(&self) -> Vec<&Step> {
        self.steps
            .iter()
            .filter(|step| step.present() && step.branch().is_none())
            .filter(|step| !self.pointer(step.id()).is_some_and(Pointer::present))
            .filter(|step| self.mark(step.id()).is_some_and(Mark::is_complete))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use crate::ids::{FracKey, ThreadId};
    use crate::records::{MarkStatus, Visibility};
    use crate::time::Stamp;

    use super::*;

    #[test]
    fn a_roadmap_takes_every_change_said_of_it_and_none_said_of_another() {
        let home = TreeId::new("t_0000000000000001").unwrap();
        let goal = TreeId::new("t_0000000000000002").unwrap();
        let step = |id: &str| StepId::new(id).unwrap();
        let build = KindId::new("build").unwrap();
        let roadmap = |tree: TreeId| {
            let meta = Meta::new("Original".to_owned()).with_guide("Slowly.".to_owned(), true);
            let steps = vec![
                Step::new(step("Big task"), Stamp::UNSET, FracKey::new("a0")).with_present(false),
                Step::new(step("Small task"), Stamp::UNSET, FracKey::new("a1")),
            ];
            let kinds = vec![
                Kind::new(build.clone(), Stamp::UNSET, FracKey::new("a0")).with_present(false),
            ];
            Roadmap::new(tree, Some(meta), steps, vec![], kinds, vec![], vec![]).unwrap()
        };
        let changes = Changes::new(vec![
            Change::ReachWritten {
                tree: home,
                reach: Visibility::Public,
            },
            Change::GuideOwned { tree: home },
            Change::StepRevived {
                tree: home,
                step: step("Big task"),
            },
            Change::StepEnded {
                tree: home,
                step: step("Small task"),
            },
            Change::KindRevived {
                tree: home,
                kind: build.clone(),
            },
            Change::SubtreeEnded { tree: home },
            Change::ThreadEnded {
                thread: ThreadId::new("about-big-task").unwrap(),
            },
        ]);

        let applied = [roadmap(home), roadmap(goal)].map(|roadmap| {
            let changed = roadmap.with_changes(&changes);
            let meta = changed.meta().map(|meta| (meta.reach(), meta.guide_inherited()));
            let steps: Vec<bool> = changed.steps().iter().map(Step::present).collect();
            let kinds: Vec<bool> = changed.kinds().iter().map(Kind::present).collect();
            (meta, steps, kinds)
        });

        assert_eq!(
            applied,
            [
                (
                    Some((Visibility::Public, false)),
                    vec![true, false],
                    vec![true]
                ),
                (
                    Some((Visibility::Private, true)),
                    vec![false, true],
                    vec![false]
                ),
            ]
        );
    }

    #[test]
    fn steps_take_authored_order_by_ord_then_birth_then_id_bytes() {
        let home = TreeId::new("t_0000000000000001").unwrap();
        let steps = [
            ("small task", "a1", Stamp::UNSET),
            ("late task", "a0", Stamp::new(2000, 0, "john")),
            ("early task", "a0", Stamp::new(1000, 0, "john")),
            ("unborn task", "a0", Stamp::UNSET),
            ("Small task", "a1", Stamp::UNSET),
            ("first task", "", Stamp::new(9000, 0, "john")),
        ]
        .map(|(id, ord, born)| Step::new(StepId::new(id).unwrap(), born, FracKey::new(ord)));

        let roadmap =
            Roadmap::new(home, None, steps.to_vec(), vec![], vec![], vec![], vec![]).unwrap();

        let ids: Vec<&str> = roadmap.steps().iter().map(|step| step.id().as_str()).collect();
        assert_eq!(
            ids,
            [
                "first task",
                "unborn task",
                "early task",
                "late task",
                "Small task",
                "small task"
            ]
        );
        assert_eq!(
            roadmap.step(&StepId::new("late task").unwrap()).map(Step::born),
            Some(&Stamp::new(2000, 0, "john"))
        );
    }

    #[test]
    fn two_records_of_one_identity_are_refused() {
        let home = TreeId::new("t_0000000000000001").unwrap();
        let big_task = StepId::new("big task").unwrap();

        let marks = vec![
            Mark::new(big_task.clone(), MarkStatus::Complete, Stamp::UNSET),
            Mark::new(big_task.clone(), MarkStatus::Unmarked, Stamp::UNSET),
        ];
        let edges = vec![
            Edge::new(big_task.clone(), big_task.clone()),
            Edge::new(big_task.clone(), big_task.clone()).with_present(false),
        ];

        let doubled_mark = Roadmap::new(home, None, vec![], vec![], vec![], marks, vec![]);
        let doubled_edge = Roadmap::new(home, None, vec![], edges, vec![], vec![], vec![]);

        assert_eq!(
            doubled_mark.map(|_| ()).map_err(|error| error.to_string()),
            Err(r#"two marks are on the step "big task""#.to_owned())
        );
        assert_eq!(
            doubled_edge.map(|_| ()).map_err(|error| error.to_string()),
            Err(r#"two edge records link "big task" to "big task""#.to_owned())
        );
    }
}

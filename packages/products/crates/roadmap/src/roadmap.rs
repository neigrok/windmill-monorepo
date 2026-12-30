use std::collections::{BTreeMap, BTreeSet};

use crate::changes::{Change, Changes};
use crate::errors::{Capacity, PlanError, RoadmapError};
use crate::ids::{FracKey, KindId, StepId, TreeId};
use crate::intent::{Record, Writes};
use crate::records::{Branch, Edge, Kind, Life, Mark, Meta, Pointer, Step};
use crate::steps::Steps;

#[derive(Clone)]
pub struct Roadmap {
    tree: TreeId,
    meta: Option<Meta>,
    steps: Steps,
    edges: Vec<Edge>,
    kinds: Vec<Kind>,
    marks: BTreeMap<StepId, Mark>,
    pointers: BTreeMap<StepId, Pointer>,
}

impl Roadmap {
    pub const MAX_STEPS: usize = 10000;
    pub const MAX_EDGES: usize = 20000;
    pub const MAX_KINDS: usize = 6;

    pub fn new(
        tree: TreeId,
        meta: Option<Meta>,
        steps: Vec<Step>,
        mut edges: Vec<Edge>,
        mut kinds: Vec<Kind>,
        marks: Vec<Mark>,
        pointers: Vec<Pointer>,
    ) -> Result<Roadmap, RoadmapError> {
        let steps = Steps::new(steps)?;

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

        kinds.sort_by(|first, second| first.authored_order().cmp(&second.authored_order()));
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
            edges,
            kinds,
            marks: marks_by_step,
            pointers: pointers_by_step,
        })
    }

    pub fn empty(tree: TreeId) -> Roadmap {
        Roadmap {
            tree,
            meta: None,
            steps: Steps::default(),
            edges: Vec::new(),
            kinds: Vec::new(),
            marks: BTreeMap::new(),
            pointers: BTreeMap::new(),
        }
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
                | Change::RoadmapEnded { .. }
                | Change::RoadmapFounded { .. }
                | Change::RoadmapPlanted { .. }
                | Change::MetaFounded { .. }
                | Change::MetaPlanted { .. }
                | Change::KindPlanted { .. }
                | Change::BranchWritten { .. }
                | Change::KindRecoloured { .. }
                | Change::StepRecoloured { .. }
                | Change::ThreadEnded { .. }
                | Change::MessageEnded { .. }
                | Change::ProposalEnded { .. }
                | Change::WriteFateEnded { .. } => {}
            }
        }

        let steps = self.steps.with_lives(&step_lives);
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

    pub fn with_meta(self, meta: Meta) -> Roadmap {
        Roadmap {
            meta: Some(meta),
            ..self
        }
    }

    // The roadmap as a reader of it plans on it: his own marks in place of its owner's, its structure the owner's.
    pub fn with_marks(self, marks: Vec<Mark>) -> Roadmap {
        Roadmap {
            marks: marks.into_iter().map(|mark| (mark.step().clone(), mark)).collect(),
            ..self
        }
    }

    pub fn with_writes(self, writes: &Writes) -> Roadmap {
        let roadmap_writes = writes.roadmap(self.tree);
        let overlay_writes = writes.overlay(self.tree);
        if roadmap_writes.is_none() && overlay_writes.is_none() {
            return self;
        }

        let mut meta = self.meta;
        let mut steps = self.steps;
        let mut edges = self.edges;
        let mut kinds = self.kinds;
        let mut marks = self.marks;
        let mut pointers = self.pointers;

        if let Some(written) = roadmap_writes {
            if let Some(write) = written.meta() {
                meta = Some(write.onto(meta.as_ref()));
            }

            steps = steps.with_writes(written.steps());

            // The links written come in the order of those held, so what stands between two of them goes over in one piece.
            let mut held = edges.into_iter();
            edges = Vec::with_capacity(held.len());
            for write in written.edges().writes() {
                let ends = (write.record().from(), write.record().to());
                let ahead = held.as_slice().partition_point(|edge| (edge.from(), edge.to()) < ends);
                edges.extend(held.by_ref().take(ahead));

                let older = held.as_slice().first();
                let older = older.filter(|edge| (edge.from(), edge.to()) == ends);
                edges.push(write.onto(older));
                if older.is_some() {
                    held.next();
                }
            }
            edges.extend(held);

            for write in written.kinds().writes() {
                match kinds.iter().position(|kind| kind.id() == write.record().id()) {
                    Some(position) => kinds[position] = write.onto(Some(&kinds[position])),
                    None => kinds.push(write.onto(None)),
                }
            }
            kinds.sort_by(|first, second| first.authored_order().cmp(&second.authored_order()));
        }

        if let Some(written) = overlay_writes {
            for write in written.marks().writes() {
                let mark = write.onto(marks.get(write.record().step()));
                marks.insert(mark.key(), mark);
            }
            for write in written.pointers().writes() {
                let pointer = write.onto(pointers.get(write.record().step()));
                pointers.insert(pointer.key(), pointer);
            }
        }

        Roadmap {
            meta,
            steps,
            edges,
            kinds,
            marks,
            pointers,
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
        self.steps.steps()
    }

    pub fn edges(&self) -> &[Edge] {
        &self.edges
    }

    pub fn kinds(&self) -> &[Kind] {
        &self.kinds
    }

    pub fn step(&self, id: &StepId) -> Option<&Step> {
        self.steps.step(id)
    }

    pub fn kind(&self, id: &KindId) -> Option<&Kind> {
        self.kinds.iter().find(|kind| kind.id() == id)
    }

    pub fn edge(&self, from: &StepId, to: &StepId) -> Option<&Edge> {
        let position =
            self.edges.binary_search_by(|edge| (edge.from(), edge.to()).cmp(&(from, to))).ok()?;

        self.edges.get(position)
    }

    pub fn has_step(&self, id: &StepId) -> bool {
        self.step(id).is_some_and(Life::present)
    }

    pub fn has_kind(&self, id: &KindId) -> bool {
        self.kind(id).is_some_and(Life::present)
    }

    pub fn has_edge(&self, from: &StepId, to: &StepId) -> bool {
        self.edge(from, to).is_some_and(Life::present)
    }

    pub fn present_steps(&self) -> usize {
        self.steps().iter().filter(|step| step.present()).count()
    }

    pub fn present_edges(&self) -> usize {
        self.edges.iter().filter(|edge| edge.present()).count()
    }

    pub fn present_kinds(&self) -> Vec<&Kind> {
        self.kinds.iter().filter(|kind| kind.present()).collect()
    }

    pub fn refuse_growth(&self, capacity: Capacity, after: usize) -> Result<(), PlanError> {
        let before = match capacity {
            Capacity::Steps => self.present_steps(),
            Capacity::Edges => self.present_edges(),
            Capacity::Kinds => self.present_kinds().len(),
        };
        let max = match capacity {
            Capacity::Steps => Roadmap::MAX_STEPS,
            Capacity::Edges => Roadmap::MAX_EDGES,
            Capacity::Kinds => Roadmap::MAX_KINDS,
        };
        if after <= max || after <= before {
            return Ok(());
        }

        Err(PlanError::OverCapacity {
            tree: self.tree,
            capacity,
            after,
            max,
        })
    }

    pub fn derived_step_id(&self, label: &str) -> StepId {
        let mut ordinal = 1;
        loop {
            let id = StepId::derived(label, ordinal);
            if self.step(&id).is_none() {
                return id;
            }

            ordinal += 1;
        }
    }

    pub fn last_step_ord(&self) -> Option<&FracKey> {
        self.steps().iter().rev().filter_map(Step::ord).find(|ord| ord.integer().is_some())
    }

    // The key of a new step: after the steps its first prerequisite leads to, or with none after the first steps, those no link leads to.
    pub fn next_step_ord(&self, prerequisite: Option<&StepId>) -> FracKey {
        let live_edges = self.edges.iter().filter(|edge| edge.present());
        let leading = live_edges.filter(|edge| prerequisite.is_none_or(|from| edge.from() == from));
        let led_to: BTreeSet<&StepId> = leading.map(Edge::to).collect();

        let siblings = self
            .steps()
            .iter()
            .filter(|step| step.present() && led_to.contains(step.id()) == prerequisite.is_some());
        let keys = siblings.filter_map(Step::ord).filter(|ord| ord.integer().is_some());
        FracKey::after(keys.max())
    }

    pub fn last_kind_ord(&self) -> Option<&FracKey> {
        self.kinds.iter().rev().filter_map(Kind::ord).find(|ord| ord.integer().is_some())
    }

    pub fn mark(&self, step: &StepId) -> Option<&Mark> {
        self.marks.get(step)
    }

    pub fn pointer(&self, step: &StepId) -> Option<&Pointer> {
        self.pointers.get(step)
    }

    // Whether the person says by a mark that its step is done. The roadmap a step opens says it of any other.
    pub fn takes_mark(&self, step: &StepId) -> bool {
        let owns_roadmap = self.step(step).is_some_and(|step| step.branch().is_some());
        !owns_roadmap && !self.pointer(step).is_some_and(Life::present)
    }

    pub fn marks(&self) -> Vec<&Mark> {
        self.marks.values().collect()
    }

    pub fn pointers(&self) -> Vec<&Pointer> {
        self.pointers.values().collect()
    }

    // The trees its present steps open, by a branch or a present pointer, whether or not they stand.
    pub fn opened_trees(&self) -> BTreeSet<TreeId> {
        let present_steps = self.steps().iter().filter(|step| step.present());

        let mut opened = BTreeSet::new();
        for step in present_steps {
            opened.extend(step.branch().map(Branch::tree));
            opened.extend(
                self.pointer(step.id()).filter(|pointer| pointer.present()).map(Pointer::opens),
            );
        }

        opened
    }

    pub fn completed_by_own_marks(&self) -> Vec<&Step> {
        self.steps()
            .iter()
            .filter(|step| step.present() && step.branch().is_none())
            .filter(|step| !self.pointer(step.id()).is_some_and(Pointer::present))
            .filter(|step| self.mark(step.id()).is_some_and(Mark::is_complete))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use proptest::test_runner::TestRunner;

    use crate::ids::{FracKey, ThreadId};
    use crate::intent::{EdgeRegister, OverlayWrites, RoadmapWrites, StepRegister, Write};
    use crate::records::{MarkStatus, Visibility};
    use crate::time::{RecordStamp, Stamp};

    use super::*;

    #[test]
    fn a_roadmap_takes_every_change_said_of_it_and_none_said_of_another() {
        let home = TreeId::new("t_0000000000000001").unwrap();
        let goal = TreeId::new("t_0000000000000002").unwrap();
        let step = |id: &str| StepId::new(id).unwrap();
        let build = KindId::new("build").unwrap();
        let roadmap = |tree: TreeId| {
            let meta = Meta::new("Original".to_owned())
                .with_guide("Slowly.".to_owned())
                .with_guide_inherited(true);
            let steps = vec![
                Step::new(step("Big task"), RecordStamp::Unstamped)
                    .with_ord(FracKey::new("a0"))
                    .with_present(false),
                Step::new(step("Small task"), RecordStamp::Unstamped).with_ord(FracKey::new("a1")),
            ];
            let kinds = vec![
                Kind::new(build.clone(), RecordStamp::Unstamped)
                    .with_ord(FracKey::new("a0"))
                    .with_present(false),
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
            Change::RoadmapEnded { tree: home },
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
            ("small task", "a1", RecordStamp::Unstamped),
            (
                "late task",
                "a0",
                RecordStamp::Minted(Stamp::new(2000, 0, "john")),
            ),
            (
                "early task",
                "a0",
                RecordStamp::Minted(Stamp::new(1000, 0, "john")),
            ),
            ("unborn task", "a0", RecordStamp::Unstamped),
            ("Small task", "a1", RecordStamp::Unstamped),
            (
                "first task",
                "",
                RecordStamp::Minted(Stamp::new(9000, 0, "john")),
            ),
        ]
        .map(|(id, ord, born)| {
            Step::new(StepId::new(id).unwrap(), born).with_ord(FracKey::new(ord))
        });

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
            Some(&RecordStamp::Minted(Stamp::new(2000, 0, "john")))
        );
    }

    #[test]
    fn a_new_step_comes_after_the_present_steps_it_stands_beside() {
        let step = |id: &str, ord: &str| {
            Step::new(StepId::new(id).unwrap(), RecordStamp::Unstamped).with_ord(FracKey::new(ord))
        };
        let edge =
            |from: &str, to: &str| Edge::new(StepId::new(from).unwrap(), StepId::new(to).unwrap());
        let steps = vec![
            step("big", "a1"),
            step("broken key", "zz"),
            step("deleted", "a7").with_present(false),
            step("small", "a3"),
            step("deleted small", "a8").with_present(false),
            step("let go", "a5"),
        ];
        let edges = vec![
            edge("big", "small"),
            edge("big", "deleted small"),
            edge("big", "let go").with_present(false),
        ];
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let roadmap = Roadmap::new(tree, None, steps, edges, vec![], vec![], vec![]).ok().unwrap();

        let next = |after: &str| roadmap.next_step_ord(Some(&StepId::new(after).unwrap()));
        assert_eq!(roadmap.next_step_ord(None), FracKey::new("a6"));
        assert_eq!(next("big"), FracKey::new("a4"));
        assert_eq!(next("small"), FracKey::new("a0"));
    }

    #[test]
    fn two_records_of_one_identity_are_refused() {
        let home = TreeId::new("t_0000000000000001").unwrap();
        let big_task = StepId::new("big task").unwrap();

        let marks = vec![
            Mark::new(
                big_task.clone(),
                MarkStatus::Complete,
                RecordStamp::Unstamped,
            ),
            Mark::new(
                big_task.clone(),
                MarkStatus::Unmarked,
                RecordStamp::Unstamped,
            ),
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

    #[test]
    fn writes_merged_land_on_a_roadmap_as_the_writes_one_after_another() {
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let step = |index: usize| StepId::new(&format!("Task {index}")).unwrap();
        let registers =
            prop::sample::subsequence(vec![StepRegister::Life, StepRegister::Label], 0..=2);
        let step_writes =
            prop::collection::vec((0..6usize, 0..3usize, any::<bool>(), registers), 0..8);
        let edge_writes = prop::collection::vec((0..6usize, 0..6usize, any::<bool>()), 0..8);
        let batch = (step_writes, edge_writes).prop_map(move |(steps, edges)| {
            let mut roadmap_writes = RoadmapWrites::default();
            for (index, label, present, registers) in steps {
                let written = Step::new(step(index), RecordStamp::Unstamped)
                    .with_ord(FracKey::new("b0"))
                    .with_label(format!("Label {label}"))
                    .with_present(present);
                roadmap_writes.add_step(Write::new(written, &registers));
            }
            for (from, to, present) in edges {
                let written = Edge::new(step(from), step(to)).with_present(present);
                roadmap_writes.add_edge(Write::new(written, &[EdgeRegister::Life]));
            }
            Writes::new(tree, roadmap_writes, OverlayWrites::default())
        });
        let held = prop::collection::vec(any::<bool>(), 0..4);
        let mut runner = TestRunner::deterministic();

        let outcome = runner.run(&(held, batch.clone(), batch), |(held, first, second)| {
            let roadmap = || {
                let steps = held
                    .iter()
                    .enumerate()
                    .map(|(index, &present)| {
                        let ord = FracKey::new(&format!("a{index}"));
                        Step::new(step(index), RecordStamp::Unstamped)
                            .with_ord(ord)
                            .with_present(present)
                    })
                    .collect();
                Roadmap::new(tree, None, steps, vec![], vec![], vec![], vec![]).unwrap()
            };
            let landed = |roadmap: Roadmap| {
                let steps: Vec<(String, String, bool, String)> = roadmap
                    .steps()
                    .iter()
                    .map(|step| {
                        let id = step.id().as_str().to_owned();
                        let ord = step.ord().unwrap().as_str().to_owned();
                        (id, step.label().to_owned(), step.present(), ord)
                    })
                    .collect();
                let edges: Vec<(String, String, bool)> = roadmap
                    .edges()
                    .iter()
                    .map(|edge| {
                        let from = edge.from().as_str().to_owned();
                        (from, edge.to().as_str().to_owned(), edge.present())
                    })
                    .collect();
                (steps, edges)
            };

            let merged = landed(roadmap().with_writes(&first.clone().merge(second.clone())));
            let in_sequence = landed(roadmap().with_writes(&first).with_writes(&second));
            prop_assert_eq!(merged, in_sequence);

            Ok(())
        });

        assert_eq!(outcome, Ok(()));
    }

    #[test]
    fn links_written_stand_where_they_would_had_they_been_read_so() {
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let step = |index: usize| StepId::new(&format!("Task {index}")).unwrap();
        let links = |held: &BTreeMap<(usize, usize), bool>| -> Vec<Edge> {
            let links = held.iter();
            links
                .map(|(&(from, to), &present)| {
                    Edge::new(step(from), step(to)).with_present(present)
                })
                .collect()
        };
        let roadmap =
            |links| Roadmap::new(tree, None, vec![], links, vec![], vec![], vec![]).unwrap();
        let some = || prop::collection::btree_map((0..5usize, 0..5usize), any::<bool>(), 0..12);
        let mut runner = TestRunner::deterministic();

        let outcome = runner.run(&(some(), some()), |(held, written)| {
            let mut writes = RoadmapWrites::default();
            for link in links(&written) {
                writes.add_edge(Write::new(link, &[EdgeRegister::Life]));
            }
            let writes = Writes::new(tree, writes, OverlayWrites::default());

            let after = roadmap(links(&held)).with_writes(&writes);

            let mut read_so = held;
            read_so.extend(written);
            let read_so = roadmap(links(&read_so));
            prop_assert_eq!(after.edges(), read_so.edges());
            Ok(())
        });

        outcome.unwrap();
    }

    #[test]
    fn a_roadmap_refuses_only_the_growth_past_its_capacity_and_lets_one_over_it_thin() {
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let legend = |count: usize| {
            let kinds = (0..count)
                .map(|index| {
                    let id = KindId::new(&format!("kind-{index}")).unwrap();
                    Kind::new(id, RecordStamp::Unstamped)
                        .with_ord(FracKey::new(&format!("a{index}")))
                })
                .collect();
            Roadmap::new(tree, None, vec![], vec![], kinds, vec![], vec![]).unwrap()
        };

        let full = legend(6);
        let over = legend(7);

        assert_eq!(full.refuse_growth(Capacity::Kinds, 6), Ok(()));
        assert_eq!(
            full.refuse_growth(Capacity::Kinds, 7),
            Err(PlanError::OverCapacity {
                tree,
                capacity: Capacity::Kinds,
                after: 7,
                max: 6,
            })
        );
        assert_eq!(over.refuse_growth(Capacity::Kinds, 7), Ok(()));
        assert_eq!(
            over.refuse_growth(Capacity::Kinds, 8),
            Err(PlanError::OverCapacity {
                tree,
                capacity: Capacity::Kinds,
                after: 8,
                max: 6,
            })
        );
    }

    #[test]
    fn a_roadmap_opens_what_its_present_steps_branch_into_or_point_at() {
        let home = TreeId::new("t_0000000000000001").unwrap();
        let tree = |n: u64| TreeId::derived(n);
        let step = |id: &str| StepId::new(id).unwrap();
        let steps = vec![
            Step::new(step("Big task"), RecordStamp::Unstamped)
                .with_branch(Some(Branch::new(tree(2), RecordStamp::Unstamped))),
            Step::new(step("Small task"), RecordStamp::Unstamped),
            Step::new(step("Gone task"), RecordStamp::Unstamped)
                .with_branch(Some(Branch::new(tree(3), RecordStamp::Unstamped)))
                .with_present(false),
            Step::new(step("Last task"), RecordStamp::Unstamped),
        ];
        let pointers = vec![
            Pointer::new(step("Small task"), tree(4), RecordStamp::Unstamped),
            Pointer::new(step("Last task"), tree(5), RecordStamp::Unstamped).with_present(false),
        ];

        let roadmap = Roadmap::new(
            home,
            None,
            steps,
            Vec::new(),
            Vec::new(),
            Vec::new(),
            pointers,
        )
        .unwrap();

        assert_eq!(roadmap.opened_trees(), BTreeSet::from([tree(2), tree(4)]));
    }
}

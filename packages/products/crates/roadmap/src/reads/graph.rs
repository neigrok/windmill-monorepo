use std::collections::{BTreeMap, BTreeSet};

use crate::ids::StepId;
use crate::reachability::{BitSet, Components, Reachability};
use crate::records::{Edge, EdgeKey, Life, Step};
use crate::roadmap::Roadmap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepState {
    Complete,
    Available,
    Locked,
}

impl StepState {
    pub fn new(complete: bool, unmet: usize) -> StepState {
        match (complete, unmet) {
            (true, _) => StepState::Complete,
            (false, 0) => StepState::Available,
            (false, _) => StepState::Locked,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Followed<'a> {
    step: &'a Step,
    linked_from: Vec<&'a StepId>,
    through_absent: bool,
}

impl<'a> Followed<'a> {
    pub fn new(
        step: &'a Step,
        mut linked_from: Vec<&'a StepId>,
        through_absent: bool,
    ) -> Followed<'a> {
        linked_from.sort();

        Followed {
            step,
            linked_from,
            through_absent,
        }
    }

    pub fn step(&self) -> &'a Step {
        self.step
    }

    pub fn linked_from(&self) -> &[&'a StepId] {
        &self.linked_from
    }

    pub fn through_absent(&self) -> bool {
        self.through_absent
    }
}

// A step that some links lead to from steps that are not there, and what it follows by those links alone: what stood before the missing steps, or nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bridged<'a> {
    step: &'a Step,
    linked_from: Vec<&'a StepId>,
    followed: Vec<Followed<'a>>,
}

impl<'a> Bridged<'a> {
    pub fn new(
        step: &'a Step,
        linked_from: Vec<&'a StepId>,
        followed: Vec<Followed<'a>>,
    ) -> Bridged<'a> {
        Bridged {
            step,
            linked_from,
            followed,
        }
    }

    pub fn step(&self) -> &'a Step {
        self.step
    }

    pub fn linked_from(&self) -> &[&'a StepId] {
        &self.linked_from
    }

    pub fn followed(&self) -> &[Followed<'a>] {
        &self.followed
    }
}

pub struct FollowGraph<'a> {
    roadmap: &'a Roadmap,
    links: Links<'a>,
    states: Vec<StepState>,
    in_degrees: Vec<usize>,
    unlocks: Vec<Vec<usize>>,
}

impl<'a> FollowGraph<'a> {
    pub fn new(roadmap: &'a Roadmap, completed: &[&Step]) -> FollowGraph<'a> {
        let links = Links::new(roadmap, completed);
        let present_count = links.steps().len();

        let mut states = Vec::with_capacity(present_count);
        let mut in_degrees = Vec::with_capacity(present_count);
        let mut unlocks = vec![Vec::new(); present_count];
        for slot in 0..present_count {
            let follows = links.follows(slot);
            let unmet = follows.difference(links.completed());
            let state = StepState::new(links.completed().contains(slot), unmet.len());

            let waits_on_one = state == StepState::Locked && unmet.len() == 1;
            match unmet.first() {
                Some(waited_on) if waits_on_one && waited_on != slot => {
                    unlocks[waited_on].push(slot)
                }
                Some(_) | None => {}
            }

            states.push(state);
            in_degrees.push(follows.len());
        }

        FollowGraph {
            roadmap,
            links,
            states,
            in_degrees,
            unlocks,
        }
    }

    pub fn roadmap(&self) -> &'a Roadmap {
        self.roadmap
    }

    pub fn steps(&self) -> &[&'a Step] {
        self.links.steps()
    }

    pub fn live_edges(&self) -> &[&'a Edge] {
        self.links.live_edges()
    }

    pub fn is_present(&self, step: &StepId) -> bool {
        self.links.slot(step).is_some()
    }

    pub fn state(&self, step: &StepId) -> Option<StepState> {
        self.links.slot(step).map(|slot| self.states[slot])
    }

    pub fn in_degree(&self, step: &StepId) -> Option<usize> {
        self.links.slot(step).map(|slot| self.in_degrees[slot])
    }

    pub fn followed(&self, step: &StepId) -> Vec<Followed<'a>> {
        let Some(slot) = self.links.slot(step) else {
            return Vec::new();
        };

        let mut parents_by_followed: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for &parent in self.links.parents(slot) {
            for followed in self.links.reached_through(parent).ones() {
                parents_by_followed.entry(followed).or_default().push(parent);
            }
        }

        parents_by_followed
            .into_iter()
            .map(|(followed, parents)| {
                let linked_from = parents.iter().map(|&parent| self.links.vertex(parent)).collect();
                let through_absent = parents.iter().any(|&parent| self.links.is_absent(parent));
                Followed::new(self.links.steps()[followed], linked_from, through_absent)
            })
            .collect()
    }

    // The steps that these links lead to from one that is not there. A link from a step that is there is direct, and bridges nothing.
    pub fn bridged(&self, links: &BTreeSet<EdgeKey>) -> Vec<Bridged<'a>> {
        let mut absent_by_step: BTreeMap<usize, Vec<&'a StepId>> = BTreeMap::new();
        for link in links {
            let Some(slot) = self.links.slot(link.to()) else {
                continue;
            };
            let parents = self.links.parents(slot).iter();
            let mut absent = parents.filter(|&&parent| self.links.is_absent(parent));
            if let Some(&from) = absent.find(|&&parent| self.links.vertex(parent) == link.from()) {
                absent_by_step.entry(slot).or_default().push(self.links.vertex(from));
            }
        }

        let bridged = absent_by_step.into_iter().map(|(slot, linked_from)| {
            let step = self.links.steps()[slot];
            let followed = self.followed(step.id()).into_iter().filter_map(|followed| {
                let through = followed.linked_from().iter().copied();
                let through: Vec<&StepId> =
                    through.filter(|from| linked_from.contains(from)).collect();

                let is_through = !through.is_empty();
                is_through.then(|| Followed::new(followed.step(), through, true))
            });
            let followed = followed.collect();
            Bridged::new(step, linked_from, followed)
        });
        bridged.collect()
    }

    pub fn unmet(&self, step: &StepId) -> Vec<&'a Step> {
        let Some(slot) = self.links.slot(step) else {
            return Vec::new();
        };

        let unmet = self.links.follows(slot).difference(self.links.completed());

        unmet.ones().map(|unmet_slot| self.links.steps()[unmet_slot]).collect()
    }

    pub fn unlocks(&self, step: &StepId) -> Vec<&'a Step> {
        let Some(slot) = self.links.slot(step) else {
            return Vec::new();
        };

        self.unlocks[slot].iter().map(|&locked| self.links.steps()[locked]).collect()
    }

    // The step, every step before it and every step after it, in authored order; none where the step is not present.
    pub fn branch(&self, step: &StepId) -> Option<Vec<&'a Step>> {
        let slot = self.links.slot(step)?;

        let mut branch = FollowGraph::reached(slot, self.links.all_parents());
        branch.union(&FollowGraph::reached(slot, &self.links.all_children()));

        Some(self.present_steps(&branch))
    }

    // The step and every step before it: none of them can follow it, or steps would wait in a loop.
    pub fn before(&self, step: &StepId) -> Vec<&'a Step> {
        let Some(slot) = self.links.slot(step) else {
            return Vec::new();
        };

        self.present_steps(&FollowGraph::reached(slot, self.links.all_parents()))
    }

    // The step and every step after it: it can follow none of them.
    pub fn after(&self, step: &StepId) -> Vec<&'a Step> {
        let Some(slot) = self.links.slot(step) else {
            return Vec::new();
        };

        self.present_steps(&FollowGraph::reached(slot, &self.links.all_children()))
    }

    pub fn cycles(&self) -> Vec<Vec<&'a StepId>> {
        Components::cycles(self.links.all_parents())
            .into_iter()
            .map(|cycle| cycle.into_iter().map(|vertex| self.links.vertex(vertex)).collect())
            .collect()
    }

    fn links(&self) -> &Links<'a> {
        &self.links
    }

    fn reached(slot: usize, adjacent: &[Vec<usize>]) -> BitSet {
        let mut reached = BitSet::new();
        reached.insert(slot);

        let mut pending = vec![slot];
        while let Some(vertex) = pending.pop() {
            for &next in &adjacent[vertex] {
                if !reached.contains(next) {
                    reached.insert(next);
                    pending.push(next);
                }
            }
        }
        reached
    }

    fn present_steps(&self, vertices: &BitSet) -> Vec<&'a Step> {
        let present = vertices.ones().filter(|&vertex| !self.links.is_absent(vertex));

        present.map(|vertex| self.links.steps()[vertex]).collect()
    }
}

pub struct Debt<'g, 'a> {
    links: &'g Links<'a>,
    through_open: Reachability,
}

impl<'g, 'a> Debt<'g, 'a> {
    pub fn new(graph: &'g FollowGraph<'a>) -> Debt<'g, 'a> {
        let links = graph.links();

        let open_parents: Vec<Vec<usize>> = links
            .all_parents()
            .iter()
            .enumerate()
            .map(|(vertex, parents)| {
                if !links.is_open(vertex) {
                    return Vec::new();
                }
                parents.iter().copied().filter(|&parent| links.is_open(parent)).collect()
            })
            .collect();
        let open_steps: Vec<Vec<usize>> = (0..links.all_parents().len())
            .map(|vertex| {
                if links.is_absent(vertex) || links.completed().contains(vertex) {
                    return Vec::new();
                }
                vec![vertex]
            })
            .collect();
        let through_open = Reachability::new(&open_parents, &open_steps);

        Debt {
            links,
            through_open,
        }
    }

    pub fn owed(&self, step: &StepId) -> Vec<&'a Step> {
        let Some(slot) = self.links.slot(step) else {
            return Vec::new();
        };

        let mut owed = BitSet::new();
        for &parent in self.links.parents(slot) {
            owed.union(self.through_open.reached(parent));
        }

        owed.ones()
            .filter(|&owed_slot| owed_slot != slot)
            .map(|owed_slot| self.links.steps()[owed_slot])
            .collect()
    }
}

struct Links<'a> {
    steps: Vec<&'a Step>,
    vertices: Vec<&'a StepId>,
    vertex_by_step: BTreeMap<&'a StepId, usize>,
    parents: Vec<Vec<usize>>,
    live_edges: Vec<&'a Edge>,
    through_absent: Reachability,
    completed: BitSet,
}

impl<'a> Links<'a> {
    fn new(roadmap: &'a Roadmap, completed: &[&Step]) -> Links<'a> {
        let steps: Vec<&'a Step> = roadmap.steps().iter().filter(|step| step.present()).collect();
        let live_edges: Vec<&'a Edge> =
            roadmap.edges().iter().filter(|edge| edge.present()).collect();
        let present_count = steps.len();

        let mut vertices: Vec<&'a StepId> = steps.iter().map(|step| step.id()).collect();
        let mut vertex_by_step: BTreeMap<&'a StepId, usize> =
            vertices.iter().enumerate().map(|(vertex, &step)| (step, vertex)).collect();
        let mut vertex = |step: &'a StepId| {
            *vertex_by_step.entry(step).or_insert_with(|| {
                vertices.push(step);
                vertices.len() - 1
            })
        };

        let mut linked = Vec::with_capacity(live_edges.len());
        for edge in &live_edges {
            let from = vertex(edge.from());
            let to = vertex(edge.to());
            linked.push((from, to));
        }

        let mut parents = vec![Vec::new(); vertices.len()];
        for (from, to) in linked {
            parents[to].push(from);
        }

        let absent_parents: Vec<Vec<usize>> = parents
            .iter()
            .enumerate()
            .map(|(vertex, vertex_parents)| {
                if vertex < present_count {
                    return Vec::new();
                }
                vertex_parents.iter().copied().filter(|&parent| parent >= present_count).collect()
            })
            .collect();
        let present_parents: Vec<Vec<usize>> = parents
            .iter()
            .enumerate()
            .map(|(vertex, vertex_parents)| {
                if vertex < present_count {
                    return Vec::new();
                }
                vertex_parents.iter().copied().filter(|&parent| parent < present_count).collect()
            })
            .collect();
        let through_absent = Reachability::new(&absent_parents, &present_parents);

        let mut completed_slots = BitSet::new();
        for step in completed {
            match vertex_by_step.get(step.id()) {
                Some(&slot) if slot < present_count => completed_slots.insert(slot),
                Some(_) | None => {}
            }
        }

        Links {
            steps,
            vertices,
            vertex_by_step,
            parents,
            live_edges,
            through_absent,
            completed: completed_slots,
        }
    }

    fn steps(&self) -> &[&'a Step] {
        &self.steps
    }

    fn live_edges(&self) -> &[&'a Edge] {
        &self.live_edges
    }

    fn completed(&self) -> &BitSet {
        &self.completed
    }

    fn vertex(&self, vertex: usize) -> &'a StepId {
        self.vertices[vertex]
    }

    fn all_parents(&self) -> &[Vec<usize>] {
        &self.parents
    }

    fn all_children(&self) -> Vec<Vec<usize>> {
        let mut children = vec![Vec::new(); self.parents.len()];
        for (vertex, parents) in self.parents.iter().enumerate() {
            for &parent in parents {
                children[parent].push(vertex);
            }
        }
        children
    }

    fn parents(&self, vertex: usize) -> &[usize] {
        &self.parents[vertex]
    }

    fn slot(&self, step: &StepId) -> Option<usize> {
        self.vertex_by_step.get(step).copied().filter(|&vertex| !self.is_absent(vertex))
    }

    fn is_absent(&self, vertex: usize) -> bool {
        vertex >= self.steps.len()
    }

    fn is_open(&self, vertex: usize) -> bool {
        self.is_absent(vertex) || !self.completed.contains(vertex)
    }

    fn reached_through(&self, parent: usize) -> BitSet {
        if self.is_absent(parent) {
            return self.through_absent.reached(parent).clone();
        }

        let mut parent_only = BitSet::new();
        parent_only.insert(parent);
        parent_only
    }

    fn follows(&self, slot: usize) -> BitSet {
        let mut follows = BitSet::new();
        for &parent in self.parents(slot) {
            follows.union(&self.reached_through(parent));
        }

        follows
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use proptest::prelude::*;
    use proptest::test_runner::TestRunner;

    use crate::ids::{FracKey, StepId, TreeId};
    use crate::records::{Edge, Mark, MarkStatus, Step};
    use crate::roadmap::Roadmap;
    use crate::time::RecordStamp;

    use super::*;

    #[test]
    fn the_graph_reads_as_a_traversal_of_every_live_link() {
        let step_flags = prop::collection::vec((prop::bool::weighted(0.8), any::<bool>()), 1..150);
        let link_ends = prop::collection::vec(
            (0..155usize, 0..155usize, prop::bool::weighted(0.9)),
            0..320,
        );
        let mut runner = TestRunner::deterministic();

        let outcome = runner.run(&(step_flags, link_ends), |(steps, links)| {
            let home = TreeId::new("t_0000000000000001").unwrap();
            let ids: Vec<StepId> = (0..steps.len() + 5)
                .map(|index| {
                    if index < steps.len() {
                        return StepId::new(&format!("step {index:03}")).unwrap();
                    }
                    StepId::new(&format!("missing {index:03}")).unwrap()
                })
                .collect();

            let present = |index: usize| index < steps.len() && steps[index].0;
            let complete = |index: usize| present(index) && steps[index].1;

            let mut live_links: BTreeMap<(usize, usize), bool> = BTreeMap::new();
            for &(from, to, live) in &links {
                live_links.insert((from % ids.len(), to % ids.len()), live);
            }

            let records: Vec<Step> = steps
                .iter()
                .enumerate()
                .map(|(index, &(present, _))| {
                    let ord = FracKey::new(&format!("{index:03}"));
                    Step::new(ids[index].clone(), RecordStamp::Unstamped)
                        .with_ord(ord)
                        .with_present(present)
                })
                .collect();
            let marks: Vec<Mark> = steps
                .iter()
                .enumerate()
                .filter(|(_, (_, marked))| *marked)
                .map(|(index, _)| {
                    Mark::new(
                        ids[index].clone(),
                        MarkStatus::Complete,
                        RecordStamp::Unstamped,
                    )
                })
                .collect();
            let edges: Vec<Edge> = live_links
                .iter()
                .map(|(&(from, to), &live)| {
                    Edge::new(ids[from].clone(), ids[to].clone()).with_present(live)
                })
                .collect();
            let roadmap = Roadmap::new(home, None, records, edges, vec![], marks, vec![]).unwrap();

            let completed = roadmap.completed_by_own_marks();
            let graph = FollowGraph::new(&roadmap, &completed);
            let debt = Debt::new(&graph);

            let mut parents: Vec<Vec<usize>> = vec![Vec::new(); ids.len()];
            for (&(from, to), &live) in &live_links {
                if live {
                    parents[to].push(from);
                }
            }

            let reached_up =
                |start: usize, keep: &dyn Fn(usize) -> bool, pass: &dyn Fn(usize) -> bool| {
                    let mut seen = BTreeSet::new();
                    let mut reached = BTreeSet::new();
                    let mut stack = parents[start].clone();
                    while let Some(index) = stack.pop() {
                        if !seen.insert(index) {
                            continue;
                        }
                        if keep(index) {
                            reached.insert(index);
                        }
                        if pass(index) {
                            stack.extend(&parents[index]);
                        }
                    }
                    reached
                };
            let named = |indices: &BTreeSet<usize>| -> Vec<&StepId> {
                indices.iter().map(|&index| &ids[index]).collect()
            };

            let follows: Vec<BTreeSet<usize>> = (0..ids.len())
                .map(|index| reached_up(index, &present, &|above| !present(above)))
                .collect();
            let unmet: Vec<BTreeSet<usize>> = follows
                .iter()
                .map(|above| above.iter().copied().filter(|&step| !complete(step)).collect())
                .collect();

            let mut unlocks: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); ids.len()];
            for locked in (0..steps.len()).filter(|&locked| present(locked) && !complete(locked)) {
                match unmet[locked].iter().copied().collect::<Vec<usize>>()[..] {
                    [waited_on] if waited_on != locked => {
                        unlocks[waited_on].insert(locked);
                    }
                    _ => {}
                }
            }

            for index in (0..steps.len()).filter(|&index| present(index)) {
                let step = &ids[index];

                let state = StepState::new(complete(index), unmet[index].len());

                let mut owed = reached_up(
                    index,
                    &|above| present(above) && !complete(above),
                    &|above| !complete(above),
                );
                owed.remove(&index);

                let followed: Vec<(&StepId, Vec<&StepId>, bool)> = follows[index]
                    .iter()
                    .map(|&above| {
                        let through: Vec<usize> = parents[index]
                            .iter()
                            .copied()
                            .filter(|&parent| {
                                parent == above
                                    || (!present(parent) && follows[parent].contains(&above))
                            })
                            .collect();
                        let mut linked_from: Vec<&StepId> =
                            through.iter().map(|&parent| &ids[parent]).collect();
                        linked_from.sort();
                        let through_absent = through.iter().any(|&parent| !present(parent));
                        (&ids[above], linked_from, through_absent)
                    })
                    .collect();

                let read_followed: Vec<(&StepId, Vec<&StepId>, bool)> = graph
                    .followed(step)
                    .iter()
                    .map(|entry| {
                        let linked_from = entry.linked_from().to_vec();
                        (entry.step().id(), linked_from, entry.through_absent())
                    })
                    .collect();
                let read_unmet: Vec<&StepId> =
                    graph.unmet(step).into_iter().map(Step::id).collect();
                let read_owed: Vec<&StepId> = debt.owed(step).into_iter().map(Step::id).collect();
                let read_unlocks: Vec<&StepId> =
                    graph.unlocks(step).into_iter().map(Step::id).collect();

                prop_assert_eq!(graph.state(step), Some(state));
                prop_assert_eq!(graph.in_degree(step), Some(follows[index].len()));
                prop_assert_eq!(read_unmet, named(&unmet[index]));
                prop_assert_eq!(read_owed, named(&owed));
                prop_assert_eq!(read_unlocks, named(&unlocks[index]));
                prop_assert_eq!(read_followed, followed);
            }

            Ok(())
        });

        assert_eq!(outcome, Ok(()));
    }

    #[test]
    fn a_branch_goes_through_a_missing_step_and_leaves_out_what_stands_beside_it() {
        let step = |id: &str| Step::new(StepId::new(id).unwrap(), RecordStamp::Unstamped);
        let edge =
            |from: &str, to: &str| Edge::new(StepId::new(from).unwrap(), StepId::new(to).unwrap());
        let roadmap = Roadmap::new(
            TreeId::new("t_0000000000000001").unwrap(),
            None,
            vec![step("first"), step("last"), step("middle"), step("sibling")],
            vec![
                edge("first", "missing"),
                edge("missing", "middle"),
                edge("middle", "last"),
                edge("last", "middle"),
                edge("first", "sibling"),
            ],
            vec![],
            vec![],
            vec![],
        )
        .unwrap();
        let graph = FollowGraph::new(&roadmap, &[]);
        let branch = |id: &str| -> Option<Vec<&str>> {
            let steps = graph.branch(&StepId::new(id).unwrap())?;
            Some(steps.into_iter().map(|step| step.id().as_str()).collect())
        };

        assert_eq!(branch("middle"), Some(vec!["first", "last", "middle"]));
        assert_eq!(branch("sibling"), Some(vec!["first", "sibling"]));
        assert_eq!(branch("missing"), None);

        let reached = |steps: Vec<&Step>| -> Vec<String> {
            steps.iter().map(|step| step.id().as_str().to_owned()).collect()
        };
        let sibling = StepId::new("sibling").unwrap();
        let first = StepId::new("first").unwrap();
        let missing = StepId::new("missing").unwrap();
        assert_eq!(reached(graph.before(&sibling)), ["first", "sibling"]);
        assert_eq!(reached(graph.after(&sibling)), ["sibling"]);
        let all = ["first", "last", "middle", "sibling"];
        assert_eq!(reached(graph.after(&first)), all);
        assert_eq!(reached(graph.after(&missing)), Vec::<String>::new());
    }
}

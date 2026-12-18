use std::collections::BTreeMap;

use crate::account::{Account, Opening, OpeningStatus, StaleBranch, WayBack};
use crate::ids::{StepId, TreeId};
use crate::reads::graph::FollowGraph;
use crate::reads::legend::Legend;
use crate::records::{Edge, Hue, Step};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed<T> {
    entries: Vec<T>,
    omitted: usize,
}

impl<T> Listed<T> {
    pub const SHOWN: usize = 50;

    pub fn new(mut entries: Vec<T>) -> Listed<T> {
        let omitted = entries.len().saturating_sub(Self::SHOWN);
        entries.truncate(Self::SHOWN);

        Listed { entries, omitted }
    }

    pub fn entries(&self) -> &[T] {
        &self.entries
    }

    pub fn omitted(&self) -> usize {
        self.omitted
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Counted<'a> {
    count: usize,
    named: Vec<&'a StepId>,
}

impl<'a> Counted<'a> {
    pub const NAMED: usize = 10;

    pub fn new(mut steps: Vec<&'a StepId>) -> Counted<'a> {
        let count = steps.len();
        steps.truncate(Self::NAMED);

        Counted {
            count,
            named: steps,
        }
    }

    pub fn count(&self) -> usize {
        self.count
    }

    pub fn named(&self) -> &[&'a StepId] {
        &self.named
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SmellKind {
    LabelTooLong,
    EmptyIcon,
    HighInDegree,
    UnclaimedHue(Hue),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Smell<'a> {
    kind: SmellKind,
    steps: Counted<'a>,
}

impl<'a> Smell<'a> {
    pub fn new(kind: SmellKind, steps: Vec<&'a StepId>) -> Smell<'a> {
        Smell {
            kind,
            steps: Counted::new(steps),
        }
    }

    pub fn kind(&self) -> SmellKind {
        self.kind
    }

    pub fn steps(&self) -> &Counted<'a> {
        &self.steps
    }
}

pub struct GraphFaults<'a> {
    cycles: Listed<Counted<'a>>,
    absent_cycles: Listed<Counted<'a>>,
    missing_edges: Listed<&'a Edge>,
    self_edges: Listed<&'a Edge>,
}

impl<'a> GraphFaults<'a> {
    pub fn new(graph: &FollowGraph<'a>) -> GraphFaults<'a> {
        let roadmap = graph.roadmap();

        let mut cycles = Vec::new();
        let mut absent_cycles = Vec::new();
        for mut cycle in graph.cycles() {
            let mut present_steps: Vec<&'a StepId> =
                cycle.iter().copied().filter(|step| graph.is_present(step)).collect();
            if present_steps.is_empty() {
                cycle.sort();
                absent_cycles.push(cycle);
                continue;
            }

            present_steps.sort();
            cycles.push(present_steps);
        }
        cycles.sort();
        absent_cycles.sort();
        let counted_cycles: Vec<Counted<'a>> = cycles.into_iter().map(Counted::new).collect();
        let counted_absent_cycles: Vec<Counted<'a>> =
            absent_cycles.into_iter().map(Counted::new).collect();

        let missing_edges: Vec<&'a Edge> = graph
            .live_edges()
            .iter()
            .copied()
            .filter(|edge| roadmap.step(edge.from()).is_none() || roadmap.step(edge.to()).is_none())
            .collect();
        let self_edges: Vec<&'a Edge> =
            graph.live_edges().iter().copied().filter(|edge| edge.from() == edge.to()).collect();

        GraphFaults {
            cycles: Listed::new(counted_cycles),
            absent_cycles: Listed::new(counted_absent_cycles),
            missing_edges: Listed::new(missing_edges),
            self_edges: Listed::new(self_edges),
        }
    }

    pub fn cycles(&self) -> &Listed<Counted<'a>> {
        &self.cycles
    }

    pub fn absent_cycles(&self) -> &Listed<Counted<'a>> {
        &self.absent_cycles
    }

    pub fn missing_edges(&self) -> &Listed<&'a Edge> {
        &self.missing_edges
    }

    pub fn self_edges(&self) -> &Listed<&'a Edge> {
        &self.self_edges
    }
}

// The smells come in the order they are answered: each hue no kind claims, then each flag a step can raise.
pub struct Diagnostics<'a> {
    faults: GraphFaults<'a>,
    smells: Vec<Smell<'a>>,
    legend_empty: bool,
}

impl<'a> Diagnostics<'a> {
    pub const LONG_LABEL_BYTES: usize = 256;
    pub const HIGH_IN_DEGREE: usize = 4;

    pub fn new(graph: &FollowGraph<'a>) -> Diagnostics<'a> {
        let roadmap = graph.roadmap();
        let legend = Legend::new(roadmap);
        let legend_empty = legend.kinds().is_empty() && !graph.steps().is_empty();

        let mut steps_by_id: Vec<&'a Step> = graph.steps().to_vec();
        steps_by_id.sort_by_key(|step| step.id());

        let mut long_labels = Vec::new();
        let mut empty_icons = Vec::new();
        let mut high_in_degrees = Vec::new();
        let mut unclaimed: BTreeMap<Hue, Vec<&'a StepId>> = BTreeMap::new();
        for step in steps_by_id {
            if step.label().len() > Self::LONG_LABEL_BYTES {
                long_labels.push(step.id());
            }
            if step.icon().is_empty() {
                empty_icons.push(step.id());
            }
            if graph.in_degree(step.id()).is_some_and(|in_degree| in_degree > Self::HIGH_IN_DEGREE)
            {
                high_in_degrees.push(step.id());
            }
            if !legend_empty && !legend.claims(step.color()) {
                unclaimed.entry(step.color()).or_default().push(step.id());
            }
        }

        let unclaimed_hues: Vec<Smell<'a>> = unclaimed
            .into_iter()
            .map(|(hue, steps)| Smell::new(SmellKind::UnclaimedHue(hue), steps))
            .collect();
        let flagged = [
            Smell::new(SmellKind::LabelTooLong, long_labels),
            Smell::new(SmellKind::EmptyIcon, empty_icons),
            Smell::new(SmellKind::HighInDegree, high_in_degrees),
        ];
        let smells: Vec<Smell<'a>> = unclaimed_hues
            .into_iter()
            .chain(flagged)
            .filter(|smell| smell.steps().count() > 0)
            .collect();

        Diagnostics {
            faults: GraphFaults::new(graph),
            smells,
            legend_empty,
        }
    }

    pub fn faults(&self) -> &GraphFaults<'a> {
        &self.faults
    }

    pub fn smells(&self) -> &[Smell<'a>] {
        &self.smells
    }

    pub fn legend_empty(&self) -> bool {
        self.legend_empty
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeLoop {
    step: StepId,
    path: Vec<TreeId>,
    path_omitted: usize,
}

impl TreeLoop {
    pub const PATH_SHOWN: usize = 8;

    pub fn new(step: StepId, mut path: Vec<TreeId>) -> TreeLoop {
        let path_omitted = path.len().saturating_sub(Self::PATH_SHOWN);
        path.truncate(Self::PATH_SHOWN);

        TreeLoop {
            step,
            path,
            path_omitted,
        }
    }

    pub fn step(&self) -> &StepId {
        &self.step
    }

    pub fn path(&self) -> &[TreeId] {
        &self.path
    }

    pub fn path_omitted(&self) -> usize {
        self.path_omitted
    }
}

pub struct PointerDiagnostics<'a> {
    tree_loops: Listed<TreeLoop>,
    dangling: Listed<&'a Opening>,
    stale_branches: Listed<&'a StaleBranch>,
}

impl<'a> PointerDiagnostics<'a> {
    pub fn new(account: &'a Account, tree: TreeId) -> PointerDiagnostics<'a> {
        let ways = account.ways_back(tree);
        let mut openings = account.openings(tree);
        openings.sort_by_key(|opening| opening.step());

        let mut tree_loops = Vec::new();
        let mut dangling = Vec::new();
        for opening in openings {
            if opening.status() == OpeningStatus::Dangling {
                dangling.push(opening);
                continue;
            }
            let Some(way) = ways.get(&opening.tree()) else {
                continue;
            };

            let mut path = vec![opening.tree()];
            let mut next = way.next();
            while let Some(nearer) = next {
                path.push(nearer);
                next = ways.get(&nearer).copied().and_then(WayBack::next);
            }
            tree_loops.push(TreeLoop::new(opening.step().clone(), path));
        }

        let mut stale_branches: Vec<&'a StaleBranch> =
            account.stale_branches(tree).iter().collect();
        stale_branches.sort_by_key(|stale| stale.step());

        PointerDiagnostics {
            tree_loops: Listed::new(tree_loops),
            dangling: Listed::new(dangling),
            stale_branches: Listed::new(stale_branches),
        }
    }

    pub fn tree_loops(&self) -> &Listed<TreeLoop> {
        &self.tree_loops
    }

    pub fn dangling(&self) -> &Listed<&'a Opening> {
        &self.dangling
    }

    pub fn stale_branches(&self) -> &Listed<&'a StaleBranch> {
        &self.stale_branches
    }
}

#[cfg(test)]
mod tests {
    use crate::ids::{AccountId, FracKey};
    use crate::records::{Meta, Pointer, Tree};
    use crate::roadmap::Roadmap;
    use crate::time::RecordStamp;

    use super::*;

    fn opening_roadmap(tree: TreeId, title: &str, opens: &[(&str, TreeId)]) -> Roadmap {
        let steps = opens
            .iter()
            .map(|&(step, _)| {
                Step::new(StepId::new(step).unwrap(), RecordStamp::Unstamped)
                    .with_ord(FracKey::new(step))
            })
            .collect();
        let pointers = opens
            .iter()
            .map(|&(step, opened)| {
                Pointer::new(StepId::new(step).unwrap(), opened, RecordStamp::Unstamped)
            })
            .collect();
        let meta = Meta::new(title.to_owned());

        Roadmap::new(tree, Some(meta), steps, vec![], vec![], vec![], pointers).unwrap()
    }

    #[test]
    fn a_loop_path_takes_the_smaller_tree_id_where_two_ways_back_tie() {
        let origin = TreeId::new("t_0000000000000001").unwrap();
        let bravo = TreeId::new("t_000000000000000b").unwrap();
        let charlie = TreeId::new("t_000000000000000c").unwrap();
        let papa = TreeId::new("t_0000000000000010").unwrap();
        let quebec = TreeId::new("t_0000000000000011").unwrap();
        let target = TreeId::new("t_00000000000000ff").unwrap();

        let trees = [origin, bravo, charlie, papa, quebec, target].map(|id| Tree::new(id, None));
        let roadmaps = vec![
            opening_roadmap(
                origin,
                "Origin",
                &[("to bravo", bravo), ("to charlie", charlie)],
            ),
            opening_roadmap(bravo, "Bravo", &[("to quebec", quebec)]),
            opening_roadmap(charlie, "Charlie", &[("to papa", papa)]),
            opening_roadmap(papa, "Papa", &[("to target", target)]),
            opening_roadmap(quebec, "Quebec", &[("to target", target)]),
            opening_roadmap(target, "Target", &[("back to origin", origin)]),
        ];
        let account = Account::new(AccountId::new("John Doe"), trees.to_vec(), roadmaps).unwrap();

        let diagnostics = PointerDiagnostics::new(&account, target);

        let loops: Vec<(&str, Vec<Option<&str>>, usize)> = diagnostics
            .tree_loops()
            .entries()
            .iter()
            .map(|tree_loop| {
                let titles = tree_loop.path().iter().map(|&tree| account.title(tree)).collect();
                (tree_loop.step().as_str(), titles, tree_loop.path_omitted())
            })
            .collect();
        assert_eq!(
            loops,
            [(
                "back to origin",
                vec![
                    Some("Origin"),
                    Some("Bravo"),
                    Some("Quebec"),
                    Some("Target")
                ],
                0
            )]
        );
    }
}

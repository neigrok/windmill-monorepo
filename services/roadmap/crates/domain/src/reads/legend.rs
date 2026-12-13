use std::collections::BTreeMap;

use crate::ids::KindId;
use crate::reads::graph::FollowGraph;
use crate::records::{Hue, Kind, Life};
use crate::roadmap::Roadmap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HueCollision<'a> {
    hue: Hue,
    owner: &'a KindId,
    others: Vec<&'a KindId>,
}

impl<'a> HueCollision<'a> {
    pub fn new(hue: Hue, owner: &'a KindId, mut others: Vec<&'a KindId>) -> HueCollision<'a> {
        others.sort();

        HueCollision { hue, owner, others }
    }

    pub fn hue(&self) -> Hue {
        self.hue
    }

    pub fn owner(&self) -> &'a KindId {
        self.owner
    }

    pub fn others(&self) -> &[&'a KindId] {
        &self.others
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LegendEntry<'a> {
    hue: Hue,
    kind: Option<&'a KindId>,
    steps: usize,
}

impl<'a> LegendEntry<'a> {
    pub fn new(hue: Hue, kind: Option<&'a KindId>, steps: usize) -> LegendEntry<'a> {
        LegendEntry { hue, kind, steps }
    }

    pub fn hue(self) -> Hue {
        self.hue
    }

    pub fn kind(self) -> Option<&'a KindId> {
        self.kind
    }

    pub fn steps(self) -> usize {
        self.steps
    }
}

pub struct Legend<'a> {
    kinds: Vec<&'a Kind>,
    kinds_by_hue: BTreeMap<Hue, Vec<&'a Kind>>,
    steps_by_hue: BTreeMap<Hue, usize>,
}

impl<'a> Legend<'a> {
    pub fn new(roadmap: &'a Roadmap) -> Legend<'a> {
        let kinds: Vec<&'a Kind> = roadmap.kinds().iter().filter(|kind| kind.present()).collect();

        let mut kinds_by_hue: BTreeMap<Hue, Vec<&'a Kind>> = BTreeMap::new();
        for &kind in &kinds {
            kinds_by_hue.entry(kind.hue()).or_default().push(kind);
        }
        for hue_kinds in kinds_by_hue.values_mut() {
            hue_kinds.sort_by(|first, second| {
                (first.born(), first.id()).cmp(&(second.born(), second.id()))
            });
        }

        let mut steps_by_hue: BTreeMap<Hue, usize> = BTreeMap::new();
        for step in roadmap.steps().iter().filter(|step| step.present()) {
            *steps_by_hue.entry(step.color()).or_default() += 1;
        }

        Legend {
            kinds,
            kinds_by_hue,
            steps_by_hue,
        }
    }

    pub fn kinds(&self) -> &[&'a Kind] {
        &self.kinds
    }

    pub fn steps(&self, hue: Hue) -> usize {
        self.steps_by_hue.get(&hue).copied().unwrap_or(0)
    }

    pub fn claims(&self, hue: Hue) -> bool {
        self.kinds_by_hue.contains_key(&hue)
    }

    pub fn owner(&self, hue: Hue) -> Option<&'a Kind> {
        self.kinds_by_hue.get(&hue).and_then(|hue_kinds| hue_kinds.first()).copied()
    }

    pub fn owners(&self) -> Vec<&'a Kind> {
        let mut owners: Vec<&'a Kind> =
            self.kinds_by_hue.values().filter_map(|hue_kinds| hue_kinds.first()).copied().collect();
        owners.sort_by_key(|owner| owner.hue().name());

        owners
    }

    pub fn collisions(&self) -> Vec<HueCollision<'a>> {
        let mut collisions: Vec<HueCollision<'a>> = self
            .kinds_by_hue
            .iter()
            .filter_map(|(&hue, hue_kinds)| {
                let (owner, others) = hue_kinds.split_first()?;
                if others.is_empty() {
                    return None;
                }

                let other_ids = others.iter().map(|kind| kind.id()).collect();
                Some(HueCollision::new(hue, owner.id(), other_ids))
            })
            .collect();
        collisions.sort_by_key(|collision| collision.hue().name());

        collisions
    }

    pub fn shown(&self) -> Vec<LegendEntry<'a>> {
        let owned = self
            .kinds
            .iter()
            .filter(|kind| self.owner(kind.hue()).is_some_and(|owner| owner.id() == kind.id()))
            .map(|kind| LegendEntry::new(kind.hue(), Some(kind.id()), self.steps(kind.hue())));
        let unclaimed = Hue::palette()
            .into_iter()
            .filter(|&hue| !self.claims(hue) && self.steps(hue) > 0)
            .map(|hue| LegendEntry::new(hue, None, self.steps(hue)));

        owned.chain(unclaimed).collect()
    }

    pub fn choices(&self) -> Vec<LegendEntry<'a>> {
        let named: Vec<LegendEntry<'a>> = self
            .shown()
            .into_iter()
            .filter(|entry| {
                entry.kind().is_some()
                    && self.owner(entry.hue()).is_some_and(|owner| !owner.label().is_empty())
            })
            .collect();
        let unnamed: Vec<LegendEntry<'a>> = Hue::palette()
            .into_iter()
            .filter(|&hue| named.iter().all(|entry| entry.hue() != hue))
            .map(|hue| LegendEntry::new(hue, None, self.steps(hue)))
            .collect();

        named.into_iter().chain(unnamed).collect()
    }

    pub fn free_hue(&self) -> Option<Hue> {
        let shown = self.shown();

        Hue::palette().into_iter().find(|&hue| shown.iter().all(|entry| entry.hue() != hue))
    }

    pub fn filters(&self) -> Vec<LegendEntry<'a>> {
        let worn: Vec<LegendEntry<'a>> =
            self.shown().into_iter().filter(|entry| entry.steps() > 0).collect();
        if worn.len() < 2 {
            return Vec::new();
        }

        worn
    }

    pub fn dominant_hue(&self, graph: &FollowGraph<'a>) -> Option<Hue> {
        let peak = self.steps_by_hue.values().max()?;
        let most_worn: Vec<Hue> = self
            .steps_by_hue
            .iter()
            .filter(|&(_, count)| count == peak)
            .map(|(&hue, _)| hue)
            .collect();
        if let [hue] = most_worn[..] {
            return Some(hue);
        }

        graph
            .steps()
            .iter()
            .min_by_key(|step| (graph.in_degree(step.id()).unwrap_or(0) > 0, step.id()))
            .map(|step| step.color())
    }

    pub fn removable(&self) -> Vec<&'a KindId> {
        self.kinds.iter().filter(|kind| self.steps(kind.hue()) == 0).map(|kind| kind.id()).collect()
    }
}

#[cfg(test)]
mod tests {
    use crate::ids::{FracKey, StepId, TreeId};
    use crate::records::{Edge, Step};
    use crate::time::RecordStamp;

    use super::*;

    #[test]
    fn a_tie_for_the_most_worn_hue_breaks_to_the_first_step_that_follows_nothing() {
        let step = |id: &str, hue: Hue| {
            Step::new(
                StepId::new(id).unwrap(),
                RecordStamp::Unstamped,
                FracKey::new(id),
            )
            .with_color(hue)
        };
        let edge =
            |from: &str, to: &str| Edge::new(StepId::new(from).unwrap(), StepId::new(to).unwrap());
        let tied = Roadmap::new(
            TreeId::new("t_0000000000000001").unwrap(),
            None,
            vec![
                step("Alpha", Hue::Olive),
                step("Bravo", Hue::Sky),
                step("Charlie", Hue::Olive),
                step("Zulu", Hue::Sky),
            ],
            vec![edge("Zulu", "Alpha"), edge("Bravo", "Charlie")],
            vec![],
            vec![],
            vec![],
        )
        .unwrap();
        let led = Roadmap::new(
            TreeId::new("t_0000000000000002").unwrap(),
            None,
            vec![
                step("Alpha", Hue::Olive),
                step("Bravo", Hue::Sky),
                step("Charlie", Hue::Sky),
            ],
            vec![],
            vec![],
            vec![],
            vec![],
        )
        .unwrap();

        let dominant = [&tied, &led].map(|roadmap| {
            let graph = FollowGraph::new(roadmap, &[]);
            Legend::new(roadmap).dominant_hue(&graph)
        });

        assert_eq!(dominant, [Some(Hue::Sky), Some(Hue::Sky)]);
    }
}

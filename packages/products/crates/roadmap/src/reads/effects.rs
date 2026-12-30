use std::collections::{BTreeMap, BTreeSet};

use crate::errors::RoadmapError;
use crate::ids::StepId;
use crate::reads::graph::{FollowGraph, StepState};
use crate::records::{EdgeKey, Mark, Step};
use crate::roadmap::Roadmap;
use crate::time::RecordStamp;
use crate::written_plan::imported::Graft;

// What an act on some steps of a roadmap would do to the rest of it, told before it is done.
pub struct Effects<'g, 'a> {
    graph: &'g FollowGraph<'a>,
    chosen: BTreeSet<&'g StepId>,
}

impl<'g, 'a> Effects<'g, 'a> {
    pub fn new(graph: &'g FollowGraph<'a>, chosen: &'g [StepId]) -> Effects<'g, 'a> {
        Effects {
            graph,
            chosen: chosen.iter().collect(),
        }
    }

    // The steps that follow nothing, in authored order.
    pub fn starting(&self) -> Vec<&'a StepId> {
        let steps = self.graph.steps().iter().map(|step| step.id());
        steps.filter(|step| self.graph.in_degree(step) == Some(0)).collect()
    }

    // The one starting step of a roadmap that has no other, which it keeps.
    pub fn kept(&self) -> Option<&'a StepId> {
        match self.starting()[..] {
            [only] => Some(only),
            _ => None,
        }
    }

    // A roadmap whose steps all stand in loops has no start to take.
    pub fn takes_every_start(&self) -> bool {
        let starting = self.starting();
        !starting.is_empty() && starting.iter().all(|step| self.chosen.contains(step))
    }

    pub fn is_deletable(&self) -> bool {
        let are_there = self.chosen.iter().all(|step| self.graph.is_present(step));
        !self.chosen.is_empty() && are_there && !self.takes_every_start()
    }

    // The steps left that follow one of those chosen, in authored order.
    pub fn followers(&self) -> Vec<&'a StepId> {
        let left = self.graph.steps().iter().map(|step| step.id());
        let left = left.filter(|step| !self.chosen.contains(step));

        left.filter(|step| {
            let followed = self.graph.followed(step);
            followed.iter().any(|followed| self.chosen.contains(followed.step().id()))
        })
        .collect()
    }

    // The steps that a Reset of the one chosen locks again. Only a step that a person marks is reset.
    pub fn relocks(&self) -> Vec<&'a StepId> {
        let mut chosen = self.chosen.iter();
        let (Some(only), None) = (chosen.next(), chosen.next()) else {
            return Vec::new();
        };
        let is_reset = self.graph.roadmap().takes_mark(only)
            && self.graph.state(only) == Some(StepState::Complete);
        if !is_reset {
            return Vec::new();
        }

        let mut relocked = self.followers();
        relocked.retain(|step| self.graph.state(step) == Some(StepState::Available));
        relocked
    }

    // The steps that wait for the one chosen alone, though a person marked it done: the roadmap it opens is not, and sets the mark aside. None where no mark is set aside.
    pub fn set_aside(&self) -> Option<Vec<&'a StepId>> {
        let mut chosen = self.chosen.iter();
        let (Some(only), None) = (chosen.next(), chosen.next()) else {
            return None;
        };
        let is_marked = self.graph.roadmap().mark(only).is_some_and(Mark::is_complete);
        if !is_marked || matches!(self.graph.state(only), None | Some(StepState::Complete)) {
            return None;
        }

        Some(self.graph.unlocks(only).into_iter().map(Step::id).collect())
    }

    // Of the steps a new one would follow, those it would wait for. One that is not there holds nothing up.
    pub fn waits(&self) -> Vec<&'a StepId> {
        let steps = self.graph.steps().iter().map(|step| step.id());
        let chosen = steps.filter(|step| self.chosen.contains(step));

        chosen.filter(|step| self.graph.state(step) != Some(StepState::Complete)).collect()
    }

    // How each step of a graft lands, in its order: the roadmap's own steps stand as they do, and none of the graft's opens a roadmap.
    pub fn landing(&self, graft: &Graft) -> Result<Vec<StepState>, RoadmapError> {
        let roadmap = self.graph.roadmap();
        let brought = graft.steps().iter();
        let brought = brought.map(|step| Step::new(step.key().clone(), RecordStamp::Unstamped));
        let links = graft.whole_links();
        let grafted = Roadmap::new(
            roadmap.tree(),
            None,
            roadmap.steps().iter().cloned().chain(brought).collect(),
            roadmap.edges().iter().cloned().chain(links.iter().map(EdgeKey::edge)).collect(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
        )?;

        let landed: BTreeMap<&StepId, bool> =
            graft.steps().iter().map(|step| (step.key(), step.is_done())).collect();
        let is_complete = |step: &&Step| match landed.get(step.id()) {
            Some(&is_done) => is_done,
            None => self.graph.state(step.id()) == Some(StepState::Complete),
        };
        let completed: Vec<&Step> = grafted.steps().iter().filter(is_complete).collect();
        let graph = FollowGraph::new(&grafted, &completed);

        let states = graft.steps().iter().filter_map(|step| graph.state(step.key()));
        Ok(states.collect())
    }
}

use std::collections::{BTreeMap, BTreeSet};

use product_roadmap::account::Opening;
use product_roadmap::errors::Capacity;
use product_roadmap::ids::{KindId, StepId, TreeId};
use product_roadmap::reads::graph::{FollowGraph, StepState};
use product_roadmap::reads::legend::{Legend, LegendEntry};
use product_roadmap::records::{Hue, Kind, Step};
use product_roadmap::roadmap::Roadmap;
use product_roadmap::time::EpochMillis;
use sync_core::json::{Json, ObjectBuilder};

use crate::coach::refusal::{CoachRefusal, RefusalCode};
use crate::coach::standing::{RoadmapCopy, StandingRoadmaps};
use crate::step::workspace::Workspaces;

// How a step stands as far as this phone can tell: as the screens show it, or unknown where that waits on a roadmap that has not come.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KnownState {
    Is(StepState),
    Unknown,
}

impl KnownState {
    pub fn name(self) -> &'static str {
        match self {
            KnownState::Is(StepState::Complete) => "complete",
            KnownState::Is(StepState::Available) => "available",
            KnownState::Is(StepState::Locked) => "locked",
            KnownState::Unknown => "unknown",
        }
    }
}

// What a read may answer of a step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepField {
    Id,
    Label,
    Kind,
    State,
    Prerequisites,
    UnlockCount,
    Summary,
    Description,
    Links,
    Subtasks,
    Opens,
}

impl StepField {
    // What is answered of a step where a call asks for nothing by name.
    pub fn line() -> [StepField; 7] {
        [
            StepField::Id,
            StepField::Label,
            StepField::Kind,
            StepField::State,
            StepField::Prerequisites,
            StepField::UnlockCount,
            StepField::Summary,
        ]
    }

    pub fn all() -> [StepField; 11] {
        [
            StepField::Id,
            StepField::Label,
            StepField::Kind,
            StepField::State,
            StepField::Prerequisites,
            StepField::UnlockCount,
            StepField::Summary,
            StepField::Description,
            StepField::Links,
            StepField::Subtasks,
            StepField::Opens,
        ]
    }

    pub fn asked(names: Option<&[&str]>) -> Result<Vec<StepField>, CoachRefusal> {
        let Some(names) = names else {
            return Ok(StepField::line().into());
        };

        let fields = names.iter().map(|name| {
            let field = StepField::all().into_iter().find(|field| field.name() == *name);
            field.ok_or(CoachRefusal::new(RefusalCode::InvalidInput))
        });
        fields.collect()
    }

    pub fn name(self) -> &'static str {
        match self {
            StepField::Id => "id",
            StepField::Label => "label",
            StepField::Kind => "kind",
            StepField::State => "state",
            StepField::Prerequisites => "prerequisites",
            StepField::UnlockCount => "unlockCount",
            StepField::Summary => "summary",
            StepField::Description => "description",
            StepField::Links => "links",
            StepField::Subtasks => "subtasks",
            StepField::Opens => "opens",
        }
    }
}

// Where a step stands among those its roadmap shows.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Place<'a> {
    at: usize,
    step: &'a StepId,
}

impl<'a> Place<'a> {
    fn new(at: usize, step: &'a StepId) -> Place<'a> {
        Place { at, step }
    }
}

// One roadmap that is here whole, as its board and its graph show it.
pub struct StandingRoadmap<'a> {
    roadmap: &'a Roadmap,
    copy: &'a RoadmapCopy,
    title: &'a str,
    graph: FollowGraph<'a>,
    legend: Legend<'a>,
    openings: BTreeMap<&'a StepId, &'a Opening>,
    completions: &'a BTreeMap<StepId, Option<EpochMillis>>,
    states: BTreeMap<&'a StepId, KnownState>,
}

impl<'a> StandingRoadmap<'a> {
    pub const SUMMARY_CHARS: usize = 160;
    const NONE_DONE: &'static BTreeMap<StepId, Option<EpochMillis>> = &BTreeMap::new();

    pub fn new(
        roadmaps: &'a StandingRoadmaps,
        roadmap: &'a Roadmap,
        copy: &'a RoadmapCopy,
    ) -> StandingRoadmap<'a> {
        let tree = roadmap.tree();
        let completions = roadmaps.completions(tree).unwrap_or(StandingRoadmap::NONE_DONE);
        let completed: Vec<&Step> =
            completions.keys().filter_map(|step| roadmap.step(step)).collect();
        let graph = FollowGraph::new(roadmap, &completed);

        let openings = roadmaps.account().openings(tree).into_iter();
        let openings: BTreeMap<&StepId, &Opening> =
            openings.map(|opening| (opening.step(), opening)).collect();
        let missing = openings.values().filter(|opening| {
            !completions.contains_key(opening.step()) && roadmaps.waits_on_missing(roadmap, opening)
        });
        let missing: Vec<&StepId> = missing.map(|opening| opening.step()).collect();

        let mut standing = StandingRoadmap {
            roadmap,
            copy,
            title: roadmaps.account().title(tree).unwrap_or_default(),
            legend: Legend::new(roadmap),
            openings,
            completions,
            states: BTreeMap::new(),
            graph,
        };
        standing.states = standing.known_states(missing);
        standing
    }

    pub fn tree(&self) -> TreeId {
        self.roadmap.tree()
    }

    pub fn roadmap(&self) -> &'a Roadmap {
        self.roadmap
    }

    pub fn copy(&self) -> &'a RoadmapCopy {
        self.copy
    }

    pub fn title(&self) -> &'a str {
        self.title
    }

    pub fn graph(&self) -> &FollowGraph<'a> {
        &self.graph
    }

    pub fn completions(&self) -> &'a BTreeMap<StepId, Option<EpochMillis>> {
        self.completions
    }

    // A step it shows, by the id a call gives. One deleted is none, nor is one whose delete can still be undone.
    pub fn step(&self, named: &str) -> Result<&'a Step, CoachRefusal> {
        let step = StepId::new(named).ok().and_then(|step| self.roadmap.step(&step));

        step.filter(|step| self.graph.is_present(step.id()))
            .ok_or(CoachRefusal::naming(RefusalCode::UnknownStep, named))
    }

    pub fn state(&self, step: &StepId) -> Option<KnownState> {
        self.states.get(step).copied()
    }

    // The kinds its legend shows, in the legend's order.
    pub fn kinds(&self) -> Vec<&'a Kind> {
        let shown = self.legend.shown().into_iter().filter_map(LegendEntry::kind);

        shown.filter_map(|kind| self.roadmap.kind(kind)).collect()
    }

    pub fn kind(&self, hue: Hue) -> Option<&'a KindId> {
        self.legend.owner(hue).map(Kind::id)
    }

    // Whether so many more would pass what a roadmap may hold. A step whose delete can still be undone counts until it is gone.
    pub fn is_full_for(&self, steps: usize, links: usize, subtasks: usize) -> bool {
        let steps = self.roadmap.present_steps() + self.copy.leaving().len() + steps;
        let links = self.roadmap.present_edges() + links;
        let subtasks = self.copy.workspaces().subtasks() + subtasks;

        self.roadmap.refuse_growth(Capacity::Steps, steps).is_err()
            || self.roadmap.refuse_growth(Capacity::Edges, links).is_err()
            || subtasks > Workspaces::MAX_SUBTASKS
    }

    // Each step after all it follows, and of those that can come next the first as the roadmap has them. Steps on a loop, and those after one, come last by their ids.
    pub fn in_order(&self) -> Vec<&'a StepId> {
        let followers = self.followers();
        let mut unmet: BTreeMap<Place<'a>, usize> = BTreeMap::new();
        for &follower in followers.values().flatten() {
            *unmet.entry(follower).or_default() += 1;
        }

        let places = self.places();
        let mut ready: BTreeSet<Place<'a>> =
            places.into_iter().filter(|place| !unmet.contains_key(place)).collect();
        let mut placed = Vec::new();
        while let Some(place) = ready.pop_first() {
            placed.push(place.step);
            for &follower in followers.get(place.step).into_iter().flatten() {
                let left = unmet.entry(follower).or_default();
                *left -= 1;
                if *left == 0 {
                    unmet.remove(&follower);
                    ready.insert(follower);
                }
            }
        }

        let mut looped: Vec<&StepId> = unmet.keys().map(|place| place.step).collect();
        looped.sort();
        placed.extend(looped);
        placed
    }

    // Its title, how many of its steps stand how, and its kinds with the same of each.
    pub fn header(&self) -> Json {
        let kinds = self.kinds().into_iter().map(|kind| {
            let worn = self.graph.steps().iter().filter(|step| step.color() == kind.hue());
            ObjectBuilder::new()
                .str("id", kind.id().as_str())
                .str("label", kind.label())
                .str("hue", kind.hue().name())
                .str("description", kind.description())
                .json(
                    "counts",
                    self.counts(&worn.copied().collect::<Vec<&Step>>()),
                )
                .object()
        });

        ObjectBuilder::new()
            .str("title", self.title)
            .json("counts", self.counts(self.graph.steps()))
            .json("kinds", Json::Array(kinds.collect()))
            .object()
    }

    pub fn counts(&self, steps: &[&Step]) -> Json {
        let states: Vec<KnownState> =
            steps.iter().filter_map(|step| self.state(step.id())).collect();
        let count = |state| states.iter().filter(|&&found| found == state).count() as u64;

        ObjectBuilder::new()
            .count("total", states.len() as u64)
            .count("done", count(KnownState::Is(StepState::Complete)))
            .count("available", count(KnownState::Is(StepState::Available)))
            .count("locked", count(KnownState::Is(StepState::Locked)))
            .count("unknown", count(KnownState::Unknown))
            .object()
    }

    pub fn answered(&self, step: &'a Step, fields: &[StepField]) -> Json {
        let id = step.id();
        let line = ObjectBuilder::new().str("id", id.as_str());

        let line = fields.iter().fold(line, |line, field| match field {
            StepField::Id => line,
            StepField::Label => line.str("label", step.label()),
            StepField::Kind => {
                line.str_or_null("kind", self.kind(step.color()).map(KindId::as_str))
            }
            StepField::State => line.str_or_null("state", self.state(id).map(KnownState::name)),
            StepField::Prerequisites => {
                let followed = self.graph.followed(id);
                let followed = followed.iter().map(|followed| followed.step().id().as_str());
                line.json(
                    "prerequisites",
                    Json::Array(followed.map(|id| Json::String(id.into())).collect()),
                )
            }
            StepField::UnlockCount => {
                line.count("unlockCount", self.graph.unlocks(id).len() as u64)
            }
            StepField::Summary => line.str("summary", &StandingRoadmap::summary(step)),
            StepField::Description => line.str("description", step.description()),
            StepField::Links => line.json("links", StandingRoadmap::links(step)),
            StepField::Subtasks => {
                let subtasks = self.copy.workspaces().step(id).subtasks().iter();
                let subtasks = subtasks.map(|subtask| {
                    let label = ObjectBuilder::new().str("label", subtask.label());
                    label.bool("done", subtask.is_done()).object()
                });
                line.json("subtasks", Json::Array(subtasks.collect()))
            }
            StepField::Opens => {
                let opened = self.openings.get(id).map(|opening| opening.tree().text());
                line.str_or_null("opens", opened.as_deref())
            }
        });
        line.object()
    }

    pub fn links(step: &Step) -> Json {
        let links = step.links().iter().map(|link| {
            ObjectBuilder::new().str("url", link.url()).str("label", link.label()).object()
        });

        Json::Array(links.collect())
    }

    // The start of a description, which says by its last character that there is more.
    fn summary(step: &Step) -> String {
        let description = step.description();

        match description.char_indices().nth(StandingRoadmap::SUMMARY_CHARS) {
            Some((end, _)) => format!("{}…", &description[..end]),
            None => description.to_owned(),
        }
    }

    fn places(&self) -> Vec<Place<'a>> {
        let steps = self.graph.steps().iter().enumerate();

        steps.map(|(at, step)| Place::new(at, step.id())).collect()
    }

    // The steps that wait on each.
    fn followers(&self) -> BTreeMap<&'a StepId, Vec<Place<'a>>> {
        let mut followers: BTreeMap<&StepId, Vec<Place<'a>>> = BTreeMap::new();
        for place in self.places() {
            for followed in self.graph.followed(place.step) {
                followers.entry(followed.step().id()).or_default().push(place);
            }
        }

        followers
    }

    // Every step left that waits on one of these cannot be told of either.
    fn known_states(&self, missing: Vec<&'a StepId>) -> BTreeMap<&'a StepId, KnownState> {
        let steps = self.graph.steps().iter().map(|step| step.id());
        let mut states: BTreeMap<&StepId, KnownState> = steps
            .filter_map(|step| Some((step, KnownState::Is(self.graph.state(step)?))))
            .collect();
        if missing.is_empty() {
            return states;
        }

        let followers = self.followers();
        let mut pending = missing;
        while let Some(step) = pending.pop() {
            if states.insert(step, KnownState::Unknown) == Some(KnownState::Unknown) {
                continue;
            }
            let waiting = followers.get(step).into_iter().flatten().map(|place| place.step);
            pending.extend(waiting.filter(|step| !self.completions.contains_key(step)));
        }
        states
    }
}

#[cfg(test)]
mod tests {
    use product_roadmap::account::Account;
    use product_roadmap::ids::AccountId;
    use product_roadmap::records::{Meta, Tree};
    use product_roadmap::time::RecordStamp;

    use super::*;
    use crate::held::RoadmapDates;

    #[test]
    fn a_step_whose_delete_can_be_undone_keeps_its_room() {
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let steps = (1..Roadmap::MAX_STEPS).map(|at| {
            Step::new(
                StepId::new(&format!("step-{at}")).unwrap(),
                RecordStamp::Unstamped,
            )
        });
        let roadmap = Roadmap::new(
            tree,
            Some(Meta::new("Original roadmap".to_owned())),
            steps.collect(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
        );
        let account = Account::new(
            AccountId::new("John Doe"),
            vec![Tree::new(tree, None)],
            vec![roadmap.unwrap()],
        );
        let leaving = BTreeSet::from([StepId::new("deleted-task").unwrap()]);

        let copy = RoadmapCopy::new(None, RoadmapDates::default());
        let copies = BTreeMap::from([(tree, copy.clone().with_leaving(leaving))]);
        let roadmaps = StandingRoadmaps::new(account.unwrap(), copies, true);
        let roadmap = roadmaps.open("t_0000000000000001", None);

        let roadmap = roadmap.unwrap();
        assert!(!roadmap.is_full_for(0, 0, 0));
        assert!(roadmap.is_full_for(1, 0, 0));
    }
}

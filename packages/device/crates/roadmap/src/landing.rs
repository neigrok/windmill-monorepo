use std::collections::{BTreeMap, BTreeSet};

use product_roadmap::ids::{StepId, TreeId};
use product_roadmap::records::{Edge, EdgeKey, Life};
use product_roadmap::roadmap::Roadmap;
use sync_core::json::{Json, ObjectBuilder};

// How a link of this phone's came to the server.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkLanding {
    Waits,
    Stands,
    // The step it comes from had been deleted by then.
    MetDelete,
}

impl LinkLanding {
    // By the places of the link and of that delete among all that was taken. A delete whose place nobody kept came before nothing.
    pub fn new(is_waiting: bool, linked: Option<u64>, deleted: Option<u64>) -> LinkLanding {
        if is_waiting {
            return LinkLanding::Waits;
        }

        match deleted.zip(linked) {
            Some((deleted, linked)) if deleted < linked => LinkLanding::MetDelete,
            Some(_) | None => LinkLanding::Stands,
        }
    }
}

// What a server has taken of a phone's own writes in one roadmap, and in which order with the deletes of others.
#[derive(Debug, Default)]
pub struct LandingOrder {
    waiting_steps: BTreeSet<StepId>,
    // By the links' own order, to be found by it.
    links: Vec<(EdgeKey, LinkLanding)>,
}

impl LandingOrder {
    // The steps that a write still waits for, and how each link came.
    pub fn new(
        waiting_steps: BTreeSet<StepId>,
        mut links: Vec<(EdgeKey, LinkLanding)>,
    ) -> LandingOrder {
        links.sort_by(|(one, _), (other, _)| one.cmp(other));

        LandingOrder {
            waiting_steps,
            links,
        }
    }

    pub fn awaits(&self, step: &StepId) -> bool {
        self.waiting_steps.contains(step)
    }

    // One that nobody asked for stands.
    pub fn link(&self, link: &EdgeKey) -> LinkLanding {
        let found = self.links.binary_search_by(|(held, _)| held.cmp(link));
        let found = found.ok().and_then(|place| self.links.get(place));

        found.map_or(LinkLanding::Stands, |(_, landing)| *landing)
    }

    // Those of the links that came to a step already deleted. What was deleted after a link had come met nothing of this phone's.
    pub fn met(&self, mut links: Vec<EdgeKey>) -> Vec<EdgeKey> {
        links.retain(|link| self.link(link) == LinkLanding::MetDelete);
        links
    }
}

// What this phone made and brought back in one roadmap, noted in a row that never leaves it, until the person has been told how it landed. A step deleted elsewhere is kept nowhere else, so the note holds the name of each step a link it notes comes from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LandingNote {
    steps: Vec<StepId>,
    links: Vec<EdgeKey>,
    revived: Vec<StepId>,
    names: Vec<(StepId, String)>,
}

impl LandingNote {
    // One for each step a roadmap holds at most. The oldest goes first.
    const NAMES_KEPT: usize = Roadmap::MAX_STEPS;

    // The kind of row the registry declares it under.
    pub const KIND: &'static str = "landing";

    pub fn key(tree: TreeId) -> String {
        format!("{}:{}", LandingNote::KIND, tree.text())
    }

    // The roadmap that a row's note is about.
    pub fn noted_tree(row_key: &str) -> Option<TreeId> {
        let tree = row_key.strip_prefix(LandingNote::KIND)?.strip_prefix(':')?;

        TreeId::new(tree).ok()
    }

    // What of the row can be read: it is the phone's own, and nothing is refused for its sake.
    pub fn new(row: &Json) -> LandingNote {
        let entries = |member: &str| row.get(member).and_then(Json::as_array).unwrap_or_default();
        let step = |id: &Json| id.as_str().and_then(|id| StepId::new(id).ok());

        let links = entries("edges").iter().filter_map(|link| match link.as_array() {
            Some([from, to]) => Some(EdgeKey::new(step(from)?, step(to)?)),
            Some(_) | None => None,
        });
        let names = entries("names").iter().filter_map(|named| {
            let name = named.get("name").and_then(Json::as_str)?;
            Some((step(named.get("id")?)?, name.to_owned()))
        });

        LandingNote {
            steps: entries("nodes").iter().filter_map(step).collect(),
            links: links.collect(),
            revived: entries("revived").iter().filter_map(step).collect(),
            names: names.collect(),
        }
    }

    // What a person hears of one step: that it follows others, by its links from steps that are gone, or that it came back, where there are none.
    pub fn told(step: StepId, linked_from: Vec<StepId>) -> LandingNote {
        if linked_from.is_empty() {
            return LandingNote::default().with_revived(step);
        }

        let links = linked_from.into_iter().map(|from| EdgeKey::new(from, step.clone())).collect();
        LandingNote::default().with_made(vec![step], links, vec![])
    }

    // Steps made here, which no note holds yet, with the links made with them and the names their steps had.
    pub fn with_made(
        mut self,
        steps: Vec<StepId>,
        links: Vec<EdgeKey>,
        names: Vec<(StepId, String)>,
    ) -> LandingNote {
        self.steps.extend(steps);
        self.links.extend(links);

        let mut renamed: BTreeMap<StepId, String> = names.iter().cloned().collect();
        for (id, name) in &mut self.names {
            if let Some(newer) = renamed.remove(id) {
                *name = newer;
            }
        }
        self.names.extend(names.into_iter().filter(|(id, _)| renamed.contains_key(id)));

        let surplus = self.names.len().saturating_sub(LandingNote::NAMES_KEPT);
        self.names.drain(..surplus);

        self
    }

    // A step somebody had deleted, which a change made here brought back.
    pub fn with_revived(mut self, step: StepId) -> LandingNote {
        if !self.revived.contains(&step) {
            self.revived.push(step);
        }
        self
    }

    // With what another note of the same roadmap tells.
    pub fn joined(self, came: LandingNote) -> LandingNote {
        let steps = came.steps.into_iter().filter(|step| !self.steps.contains(step)).collect();
        let links = came.links.into_iter().filter(|link| !self.links.contains(link)).collect();

        let made = self.with_made(steps, links, came.names);
        came.revived.into_iter().fold(made, LandingNote::with_revived)
    }

    // What of it is left to be told, once a person was told of a part. What the server has taken says something now or never: by then the phone holds every delete that came before. Without an order nothing is known to be taken. A name is kept for the links that come from its step, and goes with the last of them.
    pub fn left(
        mut self,
        told: &LandingNote,
        roadmap: &Roadmap,
        order: Option<&LandingOrder>,
    ) -> LandingNote {
        let met = order.map(|order| order.met(self.crossing(roadmap))).unwrap_or_default();
        let has_met = |step: &StepId| met.iter().any(|link| link.to() == step);
        let stands = |step: &StepId| roadmap.step(step).is_some_and(Life::present);
        let is_awaited = |step: &StepId| order.is_none_or(|order| order.awaits(step));
        let is_link_awaited =
            |link: &EdgeKey| order.is_none_or(|order| order.link(link) == LinkLanding::Waits);

        let is_left = |step: &StepId| is_awaited(step) || has_met(step);
        self.steps.retain(|step| is_left(step) && !told.steps.contains(step));
        let is_left = |link: &EdgeKey| is_link_awaited(link) || met.contains(link);
        self.links.retain(|link| is_left(link) && !told.links.contains(link));
        let is_left = |step: &StepId| is_awaited(step) || stands(step);
        self.revived.retain(|step| is_left(step) && !told.revived.contains(step));

        let mut linked_from: Vec<&StepId> = self.links.iter().map(EdgeKey::from).collect();
        linked_from.sort();
        self.names.retain(|(step, _)| linked_from.binary_search(&step).is_ok());
        self
    }

    pub fn is_empty(&self) -> bool {
        self.steps.is_empty() && self.links.is_empty() && self.revived.is_empty()
    }

    // Everything whose write may still wait for the server.
    pub fn steps(&self) -> impl Iterator<Item = &StepId> {
        self.steps.iter().chain(&self.revived)
    }

    pub fn links(&self) -> &[EdgeKey] {
        &self.links
    }

    pub fn revived(&self) -> &[StepId] {
        &self.revived
    }

    pub fn has_made(&self, step: &StepId) -> bool {
        self.steps.contains(step)
    }

    // What a step was called when a link from it was made.
    pub fn name(&self, step: &StepId) -> Option<&str> {
        self.names.iter().find(|(id, _)| id == step).map(|(_, name)| name.as_str())
    }

    // Its links, and those into its steps, that come from a step that is not there, in the links' own order.
    pub fn crossing(&self, roadmap: &Roadmap) -> Vec<EdgeKey> {
        if self.steps.is_empty() && self.links.is_empty() {
            return Vec::new();
        }

        let is_there = |step: &StepId| roadmap.step(step).is_some_and(Life::present);
        let crossing = roadmap.edges().iter().filter(|edge| edge.present());
        let crossing = crossing.filter(|edge| !is_there(edge.from()) && is_there(edge.to()));

        let crossing = crossing.map(Edge::key);
        crossing
            .filter(|link| self.steps.contains(link.to()) || self.links.contains(link))
            .collect()
    }

    pub fn row(&self) -> Json {
        let text = |text: &str| Json::String(text.into());
        let ids = |steps: &[StepId]| steps.iter().map(|id| text(id.as_str())).collect();
        let links = self.links.iter();
        let links = links
            .map(|link| Json::Array([link.from(), link.to()].map(|id| text(id.as_str())).into()));
        let names = self.names.iter().map(|(id, name)| {
            ObjectBuilder::new().str("id", id.as_str()).str("name", name).object()
        });

        ObjectBuilder::new()
            .json("nodes", Json::Array(ids(&self.steps)))
            .json("edges", Json::Array(links.collect()))
            .json("revived", Json::Array(ids(&self.revived)))
            .json("names", Json::Array(names.collect()))
            .object()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(id: &str) -> StepId {
        StepId::new(id).unwrap()
    }

    #[test]
    fn a_note_says_each_step_once_by_its_newest_name() {
        let first = vec![
            (step("big"), "Big task".to_owned()),
            (step("small"), "Small task".to_owned()),
        ];
        let link = |to: &str| EdgeKey::new(step("big"), step(to));
        let note = LandingNote::default()
            .with_made(vec![step("one")], vec![link("one")], first)
            .with_revived(step("big"))
            .with_revived(step("big"))
            .with_made(
                vec![step("two")],
                vec![link("two")],
                vec![(step("big"), "Renamed task".to_owned())],
            );

        let row = r#"{"edges":[["big","one"],["big","two"]],"names":[{"id":"big","name":"Renamed task"},{"id":"small","name":"Small task"}],"nodes":["one","two"],"revived":["big"]}"#;
        assert_eq!(note.row(), Json::parse(row.as_bytes()).unwrap());
        assert_eq!(LandingNote::new(&note.row()), note);
    }

    #[test]
    fn a_note_keeps_the_newest_names_of_as_many_steps_as_a_roadmap_holds() {
        let names = (0..10_002).map(|place| (step(&format!("step {place}")), "Task".to_owned()));
        let note = LandingNote::default().with_made(vec![step("new")], vec![], names.collect());

        assert_eq!(note.names.len(), 10_000);
        assert_eq!(
            note.names.first().map(|(id, _)| id.as_str()),
            Some("step 2")
        );
    }
}

use std::collections::{BTreeMap, BTreeSet};

use product_roadmap::ids::{StepId, TreeId};
use product_roadmap::records::{Edge, EdgeKey, Life};
use product_roadmap::roadmap::Roadmap;
use sync_core::json::{Json, ObjectBuilder};

// What a server has taken of a phone's own writes in one roadmap, and in which order with the deletes of others.
#[derive(Debug, Default)]
pub struct LandingOrder {
    waiting_steps: BTreeSet<StepId>,
    waiting_links: BTreeSet<EdgeKey>,
    linked: BTreeMap<EdgeKey, u64>,
    deleted: BTreeMap<StepId, u64>,
}

impl LandingOrder {
    // The steps and the links that a write still waits for, and the places of the links and of the deletes that were taken. A delete whose place nobody kept came before nothing.
    pub fn new(
        waiting_steps: BTreeSet<StepId>,
        waiting_links: BTreeSet<EdgeKey>,
        linked: BTreeMap<EdgeKey, u64>,
        deleted: BTreeMap<StepId, u64>,
    ) -> LandingOrder {
        LandingOrder {
            waiting_steps,
            waiting_links,
            linked,
            deleted,
        }
    }

    pub fn has_taken_step(&self, step: &StepId) -> bool {
        !self.waiting_steps.contains(step)
    }

    pub fn has_taken_link(&self, link: &EdgeKey) -> bool {
        !self.waiting_links.contains(link)
    }

    // Those of the links that came to a step already deleted. What was deleted after a link had come met nothing of this phone's.
    pub fn met(&self, links: Vec<EdgeKey>) -> BTreeSet<EdgeKey> {
        let has_met = |link: &EdgeKey| {
            let order = self.deleted.get(link.from()).zip(self.linked.get(link));
            self.has_taken_link(link) && order.is_some_and(|(deleted, linked)| deleted < linked)
        };

        links.into_iter().filter(has_met).collect()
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

    // What the server has taken and that says nothing of the roadmap as it stands. By the time it has taken a write the phone holds every delete that came before, so none of this could ever say more.
    pub fn silent(&self, roadmap: &Roadmap, order: &LandingOrder) -> LandingNote {
        let met = order.met(self.crossing(roadmap));
        let met_steps: BTreeSet<&StepId> = met.iter().map(EdgeKey::to).collect();
        let stands = |step: &StepId| roadmap.step(step).is_some_and(Life::present);

        let steps = self.steps.iter().filter(|step| order.has_taken_step(step));
        let links = self.links.iter().filter(|link| order.has_taken_link(link));
        let revived = self.revived.iter().filter(|step| order.has_taken_step(step));
        LandingNote {
            steps: steps.filter(|step| !met_steps.contains(step)).cloned().collect(),
            links: links.filter(|link| !met.contains(link)).cloned().collect(),
            revived: revived.filter(|step| !stands(step)).cloned().collect(),
            names: Vec::new(),
        }
    }

    // Without what another note tells. A name is kept for the links that come from its step, and goes with the last of them.
    pub fn without(mut self, told: &LandingNote) -> LandingNote {
        let steps: BTreeSet<&StepId> = told.steps.iter().collect();
        let links: BTreeSet<&EdgeKey> = told.links.iter().collect();
        let revived: BTreeSet<&StepId> = told.revived.iter().collect();
        self.steps.retain(|step| !steps.contains(step));
        self.links.retain(|link| !links.contains(link));
        self.revived.retain(|step| !revived.contains(step));

        let linked_from: BTreeSet<&StepId> = self.links.iter().map(EdgeKey::from).collect();
        self.names.retain(|(step, _)| linked_from.contains(step));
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

    // Its links, and those into its steps, that come from a step that is not there.
    pub fn crossing(&self, roadmap: &Roadmap) -> Vec<EdgeKey> {
        let steps: BTreeSet<&StepId> = self.steps.iter().collect();
        let links: BTreeSet<&EdgeKey> = self.links.iter().collect();
        if steps.is_empty() && links.is_empty() {
            return Vec::new();
        }

        let is_there = |step: &StepId| roadmap.step(step).is_some_and(Life::present);
        let crossing = roadmap.edges().iter().filter(|edge| edge.present());
        let crossing = crossing.filter(|edge| !is_there(edge.from()) && is_there(edge.to()));
        let crossing = crossing.map(Edge::key);
        crossing.filter(|link| steps.contains(link.to()) || links.contains(link)).collect()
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

use std::collections::BTreeMap;

use product_roadmap::ids::{StepId, TreeId};
use product_roadmap::records::EdgeKey;
use product_roadmap::roadmap::Roadmap;
use sync_core::json::{Json, ObjectBuilder};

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

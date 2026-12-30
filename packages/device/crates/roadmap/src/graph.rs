use std::collections::HashSet;
use std::sync::Arc;

use device_graph::arithmetic::AngleTooLarge;
use device_graph::layout::engine::LayoutName;
use device_graph::picture::Picture;
use device_graph::roadmap::{Malformed, Roadmap};
use device_graph::steps::{Stamp, Step, StepId};
use product_roadmap::reads::graph::{FollowGraph, StepState};
use product_roadmap::time::RecordStamp;

use crate::board::BoardRow;

// Why a roadmap has no picture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unseated {
    // Its steps follow each other in a circle, which two devices can draw together that each drew a part of.
    Circle,
    // Its steps are no roadmap to the layout, or lie too far apart for it to tell where they are.
    Unfit,
}

impl From<Malformed> for Unseated {
    fn from(malformed: Malformed) -> Self {
        match malformed {
            Malformed::Cycle => Unseated::Circle,
            Malformed::DuplicateStep(_) | Malformed::UnknownStep { .. } => Unseated::Unfit,
        }
    }
}

impl From<AngleTooLarge> for Unseated {
    fn from(_: AngleTooLarge) -> Self {
        Unseated::Unfit
    }
}

// An open roadmap as its Graph shows it: the picture the web draws of it, and a row for each step, both in the roadmap's order.
#[derive(Clone)]
pub struct RoadmapGraph {
    rows: Vec<Arc<BoardRow>>,
    picture: Picture,
}

impl RoadmapGraph {
    // Seats take time and marks do not move them, so an earlier picture of the same shape lends its own.
    pub fn new(
        rows: &[Arc<BoardRow>],
        follows: &FollowGraph<'_>,
        earlier: Option<&RoadmapGraph>,
    ) -> Result<RoadmapGraph, Unseated> {
        let steps = RoadmapGraph::steps(follows);
        let seated = match earlier {
            Some(earlier) if earlier.picture.roadmap().steps() == steps => earlier.picture.clone(),
            Some(_) | None => Picture::new(Roadmap::new(steps)?, LayoutName::Bubble)?,
        };

        let is_done = |row: &&Arc<BoardRow>| row.state() == StepState::Complete;
        let done: HashSet<StepId> =
            rows.iter().filter(is_done).map(|row| StepId::new(row.step().as_str())).collect();
        Ok(RoadmapGraph {
            rows: rows.to_vec(),
            picture: seated.with_done(&done),
        })
    }

    // A step follows through one that is gone, as it does on the Board.
    fn steps(follows: &FollowGraph<'_>) -> Vec<Step> {
        let steps = follows.steps().iter().map(|step| {
            let followed = follows.followed(step.id()).into_iter();
            let followed = followed.map(|followed| StepId::new(followed.step().id().as_str()));

            Step::new(
                StepId::new(step.id().as_str()),
                step.label(),
                step.ord().map_or("", |ord| ord.as_str()),
                RoadmapGraph::stamp(step.born()),
                step.color().name(),
                followed.collect(),
            )
        });

        steps.collect()
    }

    pub(crate) fn stamp(born: &RecordStamp) -> Stamp {
        match born {
            RecordStamp::Unstamped => Stamp::new(0, 0, ""),
            RecordStamp::Minted(stamp) => {
                Stamp::new(stamp.ms(), u64::from(stamp.counter()), stamp.actor())
            }
        }
    }

    pub fn picture(&self) -> &Picture {
        &self.picture
    }

    pub fn rows(&self) -> &[Arc<BoardRow>] {
        &self.rows
    }

    // Where a step stands among the rows and in the picture.
    pub fn place(&self, step: &str) -> Option<usize> {
        self.rows.iter().position(|row| row.step().as_str() == step)
    }
}

#[cfg(test)]
mod tests {
    use device_graph::picture::Tier;
    use product_vectors::roadmap::records::{Names, RoadmapRecord};
    use serde_json::{Value, json};

    use super::*;
    use crate::open::OpenRoadmap;
    use crate::roadmap_names::RoadmapNames;

    fn open(nodes: Value, edges: Value, marks: Value) -> OpenRoadmap {
        let trees = json!([{ "id": "Home", "nodes": nodes, "edges": edges, "marks": marks }]);
        let records: Vec<RoadmapRecord> = serde_json::from_value(trees).unwrap();
        let names = Names::new(&records, None).unwrap();
        let account = RoadmapRecord::account(&records, &names).unwrap();

        OpenRoadmap::new(
            account,
            &RoadmapNames::default(),
            names.id("Home").unwrap(),
            true,
        )
        .unwrap()
    }

    #[test]
    fn a_mark_keeps_every_seat_and_a_new_name_seats_anew() {
        let edges = json!([{ "from": "big", "to": "small" }]);
        let steps = |name: &str| json!([{ "id": "big", "label": name }, { "id": "small" }]);
        let done = json!([{ "node": "big", "status": "complete" }]);

        let first = open(steps("Big task"), edges.clone(), json!([])).graph(None).unwrap();
        let marked = open(steps("Big task"), edges.clone(), done).graph(Some(&first)).unwrap();
        let renamed = open(steps("Renamed"), edges, json!([])).graph(Some(&first)).unwrap();

        assert_eq!(first.picture().tiers(), [Tier::Available, Tier::Locked]);
        assert_eq!(marked.picture().tiers(), [Tier::Complete, Tier::Available]);
        assert!(marked.picture().is_seated_as(first.picture()));
        assert!(!renamed.picture().is_seated_as(first.picture()));
        assert_eq!(marked.place("small"), Some(1));
        assert_eq!(marked.place("gone"), None);
    }

    #[test]
    fn a_step_hangs_from_what_it_follows_through_one_that_is_gone() {
        let steps = json!([{ "id": "big" }, { "id": "gone", "present": false }, { "id": "small" }]);
        let edges = json!([{ "from": "big", "to": "gone" }, { "from": "gone", "to": "small" }]);

        let graph = open(steps, edges, json!([])).graph(None).unwrap();

        let links = graph.picture().links().iter();
        let links: Vec<_> = links.map(|link| (link.from().index(), link.to().index())).collect();
        assert_eq!(links, [(0, 1)]);
    }

    #[test]
    fn steps_that_follow_each_other_in_a_circle_have_no_picture() {
        let steps = json!([{ "id": "big" }, { "id": "small" }]);
        let edges = json!([{ "from": "big", "to": "small" }, { "from": "small", "to": "big" }]);

        let circle = open(steps, edges, json!([])).graph(None);

        assert_eq!(circle.err(), Some(Unseated::Circle));
    }
}

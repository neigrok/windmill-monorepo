use std::collections::{HashMap, HashSet};

use device_graph::layout::engine::LayoutName;
use device_graph::picture::Picture;
use device_graph::roadmap::Roadmap;
use device_graph::steps::{Step, StepId as SeatedId};
use product_roadmap::ids::StepId;
use product_roadmap::records::Hue;

use crate::coach::proposals::review::{ReviewMark, ReviewStep};
use crate::graph::{RoadmapGraph, Unseated};

// What a proposal does to its roadmap, or has done, drawn over the roadmap itself: what goes and what comes stand there beside what stays.
pub struct ReviewGraph {
    picture: Picture,
    hues: Vec<Hue>,
    steps: Vec<ReviewMark>,
    links: Vec<ReviewMark>,
}

impl ReviewGraph {
    // A proposal that turns links round has them make a circle with those that take their place, and a circle has no picture. The links that go are left out of it there, and nowhere else.
    pub fn new(steps: &[ReviewStep]) -> Result<ReviewGraph, Unseated> {
        let drawn = ReviewGraph::without(steps, &HashSet::new());

        match drawn {
            Err(Unseated::Circle) => ReviewGraph::without(steps, &ReviewGraph::circling(steps)),
            Ok(_) | Err(Unseated::Unfit) => drawn,
        }
    }

    // A link by the step that follows and the one it follows.
    fn without(
        steps: &[ReviewStep],
        left_out: &HashSet<(&StepId, &StepId)>,
    ) -> Result<ReviewGraph, Unseated> {
        let mut links = Vec::new();
        let mut seated = Vec::new();
        for step in steps {
            let mut follows = Vec::new();
            for (followed, mark) in step.follows() {
                if !left_out.contains(&(step.id(), followed)) {
                    follows.push(SeatedId::new(followed.as_str()));
                    links.push(*mark);
                }
            }

            seated.push(Step::new(
                SeatedId::new(step.id().as_str()),
                step.label(),
                step.ord().map_or("", |ord| ord.as_str()),
                RoadmapGraph::stamp(step.born()),
                step.color().name(),
                follows,
            ));
        }

        let proposed = steps.iter().filter(|step| !step.is_there());
        let proposed: Vec<SeatedId> =
            proposed.map(|step| SeatedId::new(step.id().as_str())).collect();
        let done = steps.iter().filter(|step| step.is_done());
        let done = done.map(|step| SeatedId::new(step.id().as_str())).collect();
        let picture = Picture::with_proposed(Roadmap::new(seated)?, LayoutName::Bubble, &proposed)?;

        Ok(ReviewGraph {
            picture: picture.with_done(&done),
            hues: steps.iter().map(ReviewStep::color).collect(),
            steps: steps.iter().map(ReviewStep::mark).collect(),
            links,
        })
    }

    // The links that go and stand on a circle, which is where the step that is followed follows the other one too, through whatever lies between.
    fn circling(steps: &[ReviewStep]) -> HashSet<(&StepId, &StepId)> {
        let follows: HashMap<&StepId, Vec<&StepId>> = steps
            .iter()
            .map(|step| {
                (
                    step.id(),
                    step.follows().iter().map(|(followed, _)| followed).collect(),
                )
            })
            .collect();
        let leads_back = |followed: &StepId, to: &StepId| {
            let mut walked = HashSet::new();
            let mut ahead = vec![followed];
            while let Some(step) = ahead.pop() {
                if step == to {
                    return true;
                }
                if walked.insert(step) {
                    ahead.extend(follows.get(step).into_iter().flatten().copied());
                }
            }
            false
        };

        let links = steps.iter().flat_map(|step| {
            let removed = step.follows().iter().filter(|(_, mark)| *mark == ReviewMark::Removed);
            removed.map(move |(followed, _)| (step.id(), followed))
        });
        links.filter(|(step, followed)| leads_back(followed, step)).collect()
    }

    pub fn picture(&self) -> &Picture {
        &self.picture
    }

    pub fn hues(&self) -> &[Hue] {
        &self.hues
    }

    // What is done to each step, in the picture's order.
    pub fn steps(&self) -> &[ReviewMark] {
        &self.steps
    }

    // What is done to each link, in the picture's order.
    pub fn links(&self) -> &[ReviewMark] {
        &self.links
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use product_roadmap::ids::TreeId;
    use product_vectors::roadmap::records::{Names, RoadmapRecord};
    use serde_json::{Value, json};
    use sync_core::json::Json;

    use super::*;
    use crate::coach::proposals::review::ProposalReview;
    use crate::coach::proposals::review_rows::ReviewRows;
    use crate::coach::standing::{RoadmapCopy, StandingRoadmaps};
    use crate::held::RoadmapDates;

    // A roadmap of four steps with these links, and of one that was deleted.
    fn standing(links: &[(&str, &str)]) -> (StandingRoadmaps, TreeId) {
        let nodes = ["big", "small", "other", "last", "gone"]
            .map(|id| json!({ "id": id, "label": id, "present": id != "gone" }));
        let links = links.iter().map(|(from, to)| json!({ "from": from, "to": to }));
        let roadmap = json!([{ "id": "Home", "nodes": nodes, "edges": links.collect::<Value>() }]);
        let records: Vec<RoadmapRecord> = serde_json::from_value(roadmap).unwrap();
        let names = Names::new(&records, None).unwrap();
        let account = RoadmapRecord::account(&records, &names).unwrap();

        let home = names.id("Home").unwrap();
        let copy = RoadmapCopy::new(None, RoadmapDates::default());
        (
            StandingRoadmaps::new(account, BTreeMap::from([(home, copy)]), true),
            home,
        )
    }

    fn parsed(changes: &[Value]) -> Vec<Json> {
        let changes = changes.iter().map(|change| change.to_string());
        changes.map(|change| Json::parse(change.as_bytes()).unwrap()).collect()
    }

    // The Graph of these changes to such a roadmap.
    fn proposed(links: &[(&str, &str)], changes: &[Value]) -> Result<ReviewGraph, Unseated> {
        let (roadmaps, home) = standing(links);
        let review = ProposalReview::new(&roadmaps, home, &parsed(changes)).unwrap();

        ReviewGraph::new(review.steps())
    }

    // Each step and each link that does not merely stay.
    fn marked(graph: &ReviewGraph) -> (Vec<String>, Vec<String>) {
        let steps = graph.picture().roadmap().steps();
        let id = |place: usize| steps[place].id().as_str();
        let marks = graph.steps().iter().enumerate();
        let marks = marks.filter(|(_, mark)| **mark != ReviewMark::Kept);
        let links = graph.picture().links().iter().zip(graph.links());
        let links = links.filter(|(_, mark)| **mark != ReviewMark::Kept);

        (
            marks.map(|(place, mark)| format!("{} {}", id(place), mark.name())).collect(),
            links
                .map(|(link, mark)| {
                    let from = id(link.from().index());
                    format!("{from} to {} {}", id(link.to().index()), mark.name())
                })
                .collect(),
        )
    }

    #[test]
    fn what_goes_and_what_comes_is_drawn_beside_what_stays() {
        let changes = [
            json!({ "op": "add_step", "nodeId": "new", "label": "New", "prerequisites": ["small"] }),
            json!({ "op": "connect", "nodeId": "last", "prerequisiteId": "new" }),
            json!({ "op": "disconnect", "nodeId": "last", "prerequisiteId": "small" }),
            json!({ "op": "set_progress", "nodeId": "big", "status": "complete" }),
            json!({ "op": "remove_step", "nodeId": "other" }),
        ];
        let links = [("big", "small"), ("big", "other"), ("small", "last")];

        let graph = proposed(&links, &changes).unwrap();

        let (steps, links) = marked(&graph);
        assert_eq!(steps, ["big changed", "other removed", "new added"]);
        assert_eq!(
            links,
            [
                "new to last added",
                "small to last removed",
                "big to other removed",
                "small to new added"
            ]
        );
        assert_eq!(graph.picture().links().len(), 5);
        assert_eq!(graph.hues().len(), 5);
    }

    #[test]
    fn a_step_that_comes_stands_near_the_one_it_follows_and_no_other_is_moved_for_it() {
        let changes = [
            json!({ "op": "add_step", "nodeId": "new", "label": "New", "prerequisites": ["small"] }),
        ];
        let links = [("big", "small"), ("big", "other"), ("small", "last")];

        let graph = proposed(&links, &changes).unwrap();

        let roadmap = graph.picture().roadmap();
        let grown = Picture::new(roadmap.clone(), LayoutName::Bubble).unwrap();
        let seats = graph.picture().seats().iter().zip(grown.seats());
        let moved = roadmap.steps().iter().zip(seats).filter(|(_, (seat, grown))| seat != grown);
        let moved: Vec<&str> = moved.map(|(step, _)| step.id().as_str()).collect();
        assert_eq!(moved, ["new"]);
    }

    #[test]
    fn links_that_go_are_left_out_where_they_circle_with_those_that_come_and_only_there() {
        let turned = [
            json!({ "op": "disconnect", "nodeId": "big", "prerequisiteId": "small" }),
            json!({ "op": "disconnect", "nodeId": "last", "prerequisiteId": "other" }),
            json!({ "op": "connect", "nodeId": "small", "prerequisiteId": "other" }),
        ];
        let links = [("small", "big"), ("big", "other"), ("other", "last")];

        let graph = proposed(&links, &turned).unwrap();

        let (steps, links) = marked(&graph);
        assert_eq!(steps, [] as [&str; 0]);
        assert_eq!(links, ["other to last removed", "other to small added"]);
        assert_eq!(graph.picture().links().len(), 3);
    }

    #[test]
    fn a_circle_that_stands_without_the_links_that_go_has_no_picture() {
        let changes = [
            json!({ "op": "disconnect", "nodeId": "last", "prerequisiteId": "small" }),
            json!({ "op": "rename", "nodeId": "last", "label": "Renamed" }),
        ];
        let links = [("big", "small"), ("small", "big"), ("small", "last")];

        let graph = proposed(&links, &changes);

        assert_eq!(graph.err(), Some(Unseated::Circle));
    }

    #[test]
    fn once_applied_it_is_what_stands_with_what_was_made_of_it_marked() {
        let changes = parsed(&[
            json!({ "op": "add_step", "nodeId": "other", "label": "other", "prerequisites": ["big"] }),
            json!({ "op": "connect", "nodeId": "last", "prerequisiteId": "small" }),
            json!({ "op": "remove_step", "nodeId": "gone" }),
        ]);
        let (roadmaps, home) = standing(&[("big", "small"), ("big", "other"), ("small", "last")]);
        let open = roadmaps.open(&home.text(), Some(home)).unwrap();
        let rows = ReviewRows::new(&changes).recorded(Some(open.roadmap()));

        let graph = ReviewGraph::new(&ReviewStep::standing(&open, &rows)).unwrap();

        let (steps, links) = marked(&graph);
        assert_eq!(steps, ["last changed", "other added"]);
        assert_eq!(links, ["small to last added", "big to other added"]);
        assert_eq!(graph.picture().links().len(), 3);
    }

    #[test]
    fn once_applied_the_parts_of_a_split_step_are_marked_and_every_link_of_theirs() {
        let parts = ["small", "last"].map(|id| json!({ "nodeId": id, "label": id }));
        let changes = parsed(&[json!({ "op": "split", "nodeId": "gone", "parts": parts })]);
        let (roadmaps, home) = standing(&[("big", "small"), ("small", "last"), ("big", "other")]);
        let open = roadmaps.open(&home.text(), Some(home)).unwrap();
        let rows = ReviewRows::new(&changes).recorded(Some(open.roadmap()));

        let graph = ReviewGraph::new(&ReviewStep::standing(&open, &rows)).unwrap();

        let (steps, links) = marked(&graph);
        assert_eq!(steps, ["last added", "small added"]);
        assert_eq!(links, ["small to last added", "big to small added"]);
    }
}

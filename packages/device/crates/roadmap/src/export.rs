use std::sync::Arc;

use product_roadmap::reads::graph::{FollowGraph, StepState};
use product_roadmap::reads::legend::Legend;
use product_roadmap::records::{EdgeKey, Link, Meta};
use product_roadmap::written_plan::file::PlanFile;
use product_roadmap::written_plan::kinds::PlanKind;
use product_roadmap::written_plan::plan::PlanStep;

use crate::board::BoardRow;

// A roadmap as one file, which New roadmap reads back to the same steps. A step that opens another roadmap is in it as a step, done where it is shown so.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExportedRoadmap {
    file_name: String,
    text: String,
}

impl ExportedRoadmap {
    // The two characters that would end a file's name.
    const SEPARATORS: [char; 2] = ['/', ':'];

    pub fn new(
        title: &str,
        shown_name: &str,
        graph: &FollowGraph<'_>,
        rows: &[Arc<BoardRow>],
    ) -> ExportedRoadmap {
        let roadmap = graph.roadmap();
        let legend = Legend::new(roadmap);
        let owners = legend.shown().into_iter().filter_map(|entry| legend.owner(entry.hue()));
        let kinds = owners.map(|kind| {
            PlanKind::new(
                kind.id().clone(),
                kind.hue(),
                kind.label(),
                kind.description(),
            )
        });
        let kinds: Vec<PlanKind> = kinds.collect();

        let steps = rows.iter().map(|row| {
            let step = roadmap.step(row.step());
            let addresses = step.into_iter().flat_map(|step| step.links()).map(Link::url);
            PlanStep::new(row.step().clone(), row.label().to_owned(), row.hue())
                .with_done(row.state() == StepState::Complete)
                .with_description(step.map(|step| step.description().to_owned()))
                .with_addresses(addresses.map(str::to_owned).collect())
        });
        let steps: Vec<PlanStep> = steps.collect();
        let links = rows.iter().flat_map(|row| {
            let followed = graph.followed(row.step()).into_iter();
            followed.map(|followed| EdgeKey::new(followed.step().id().clone(), row.step().clone()))
        });
        let links: Vec<EdgeKey> = links.collect();

        let guide = roadmap.meta().map_or("", Meta::guide);
        let file = PlanFile::new(title, guide, &kinds, &steps, &links);
        ExportedRoadmap {
            file_name: format!(
                "{}.md",
                shown_name.replace(ExportedRoadmap::SEPARATORS, "-")
            ),
            text: file.text().to_owned(),
        }
    }

    pub fn file_name(&self) -> &str {
        &self.file_name
    }

    pub fn text(&self) -> &str {
        &self.text
    }
}

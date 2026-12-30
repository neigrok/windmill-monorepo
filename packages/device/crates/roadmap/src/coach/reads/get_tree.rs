use product_roadmap::ids::TreeId;
use product_roadmap::reads::guides::{Guide, GuideSource, Guides};
use product_roadmap::records::Meta;
use sync_core::json::{Json, ObjectBuilder};

use crate::coach::input::CallInput;
use crate::coach::pages::{EntrySource, PageEntry, ReadPages};
use crate::coach::refusal::CoachRefusal;
use crate::coach::standing::{RoadmapCopy, StandingRoadmaps};
use crate::coach::standing_roadmap::{StandingRoadmap, StepField};

// A roadmap's header, the guides to read before it is worked on, then its steps with what each follows before it.
pub struct GetTree<'c> {
    tree: &'c str,
    fields: Vec<StepField>,
    cursor: Option<&'c str>,
}

impl<'c> GetTree<'c> {
    pub fn new(input: CallInput<'c>) -> Result<GetTree<'c>, CoachRefusal> {
        Ok(GetTree {
            tree: input.text("treeId")?,
            fields: StepField::asked(input.optional_texts("fields")?.as_deref())?,
            cursor: input.optional_text("cursor")?,
        })
    }

    pub fn answer(
        &self,
        roadmaps: &StandingRoadmaps,
        about: Option<TreeId>,
    ) -> Result<Json, CoachRefusal> {
        let roadmap = roadmaps.open(self.tree, about)?;
        let guides = GetTree::guides(roadmaps, &roadmap);
        let order = roadmap.in_order();

        let name = |guide: &Json| guide.get("folderId").or(guide.get("treeId")).cloned();
        let named = guides.iter().filter_map(name);
        let read = named.chain(order.iter().map(|step| Json::String(step.as_str().into())));
        let read = Json::Array(read.collect());

        let mut entries = vec![PageEntry::made("tree", roadmap.header())];
        entries.extend(guides.into_iter().map(|guide| PageEntry::made("guides", guide)));
        let opening = entries.len();

        let steps = order.iter().filter_map(|step| roadmap.roadmap().step(step));
        entries.extend(steps.map(|step| {
            let source = EntrySource::Step {
                roadmap: &roadmap,
                step,
                fields: &self.fields,
            };
            PageEntry::new("steps", source)
        }));

        ReadPages::new(vec!["guides", "steps"], entries, read)
            .with_opening(opening)
            .page(self.cursor, Some(self.tree))
    }

    // On the person's own roadmap, that of the folder it is in, those of the roadmaps above it and its own, the farthest first. Of somebody else's, its own alone.
    fn guides(roadmaps: &StandingRoadmaps, roadmap: &StandingRoadmap<'_>) -> Vec<Json> {
        let guide = |source: GuideSource, title: &str, text: &str, is_theirs: bool| {
            let named = match source {
                GuideSource::Roadmap(tree) => ObjectBuilder::new().str("treeId", &tree.text()),
                GuideSource::Folder(folder) => ObjectBuilder::new().str("folderId", &folder.text()),
            };
            named.str("title", title).str("text", text).bool("yours", is_theirs).object()
        };
        if !roadmap.copy().is_own() {
            let text = roadmap.roadmap().meta().map_or("", Meta::guide);
            let source = GuideSource::Roadmap(roadmap.tree());
            let own = (!text.is_empty()).then(|| guide(source, roadmap.title(), text, false));
            return own.into_iter().collect();
        }

        let guides = Guides::new(roadmaps.account(), roadmap.tree());
        let read = |found: &Guide<'_>| {
            let is_own = match found.source() {
                GuideSource::Roadmap(tree) => roadmaps.copy(tree).is_some_and(RoadmapCopy::is_own),
                GuideSource::Folder(_) => true,
            };
            let is_theirs = found.own() && is_own;
            guide(found.source(), found.title(), found.text(), is_theirs)
        };
        guides.farthest_first().iter().map(read).collect()
    }
}

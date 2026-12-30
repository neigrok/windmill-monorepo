use product_roadmap::ids::{KindId, StepId, TreeId};
use product_roadmap::reads::search::{LetterFolding, StepSearch};
use product_roadmap::records::Step;
use sync_core::json::Json;

use crate::coach::input::CallInput;
use crate::coach::pages::{EntrySource, PageEntry, ReadPages};
use crate::coach::refusal::CoachRefusal;
use crate::coach::standing::StandingRoadmaps;
use crate::coach::standing_roadmap::{KnownState, StandingRoadmap, StepField};

// The steps that match everything asked, the best match of a text first. What the roadmap does not have matches none.
pub struct FindNodes<'c> {
    tree: &'c str,
    kind: Option<&'c str>,
    state: Option<&'c str>,
    query: &'c str,
    prerequisite: Option<&'c str>,
    fields: Vec<StepField>,
    cursor: Option<&'c str>,
}

impl<'c> FindNodes<'c> {
    pub fn new(input: CallInput<'c>) -> Result<FindNodes<'c>, CoachRefusal> {
        Ok(FindNodes {
            tree: input.text("treeId")?,
            kind: input.optional_text("kind")?,
            state: input.optional_text("state")?,
            query: input.optional_text("query")?.unwrap_or_default(),
            prerequisite: input.optional_text("prerequisiteId")?,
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
        let found = self.found(&roadmap);

        let read = found.iter().map(|step| Json::String(step.id().as_str().into()));
        let read = Json::Array(read.collect());
        let entries = found.into_iter().map(|step| {
            let source = EntrySource::Step {
                roadmap: &roadmap,
                step,
                fields: &self.fields,
            };
            PageEntry::new("steps", source)
        });
        ReadPages::new(vec!["steps"], entries.collect(), read).page(self.cursor, Some(self.tree))
    }

    fn found<'a>(&self, roadmap: &StandingRoadmap<'a>) -> Vec<&'a Step> {
        let search = StepSearch::new(self.query).with_folding(LetterFolding::Every);
        let search = match self.kind.map(KindId::new) {
            Some(Ok(kind)) => search.with_kind(kind),
            Some(Err(_)) => return Vec::new(),
            None => search,
        };

        let has_state = |step: &StepId| {
            let state = roadmap.state(step).map(KnownState::name);
            self.state.is_none_or(|asked| state == Some(asked))
        };
        let follows = |step: &StepId| {
            self.prerequisite.is_none_or(|asked| {
                let followed = roadmap.graph().followed(step);
                followed.iter().any(|followed| followed.step().id().as_str() == asked)
            })
        };
        let matching = search.find(roadmap.roadmap()).into_iter();
        matching.filter(|step| has_state(step.id()) && follows(step.id())).collect()
    }
}

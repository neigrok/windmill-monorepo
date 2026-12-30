use std::collections::BTreeSet;

use product_roadmap::ids::TreeId;
use sync_core::json::Json;

use crate::coach::input::CallInput;
use crate::coach::pages::{PageEntry, ReadPages};
use crate::coach::refusal::{CoachRefusal, RefusalCode};
use crate::coach::standing::StandingRoadmaps;
use crate::coach::standing_roadmap::StepField;

// Steps by their ids, in the order they were asked for.
pub struct GetNodes<'c> {
    tree: &'c str,
    steps: Vec<&'c str>,
    fields: Vec<StepField>,
    cursor: Option<&'c str>,
}

impl<'c> GetNodes<'c> {
    pub fn new(input: CallInput<'c>) -> Result<GetNodes<'c>, CoachRefusal> {
        Ok(GetNodes {
            tree: input.text("treeId")?,
            steps: input.optional_texts("nodeIds")?.unwrap_or_default(),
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

        let mut asked = BTreeSet::new();
        if let Some(twice) = self.steps.iter().find(|&&step| !asked.insert(step)) {
            return Err(CoachRefusal::naming(RefusalCode::InvalidInput, twice));
        }
        let steps = self.steps.iter().map(|step| roadmap.step(step));
        let steps = steps.collect::<Result<Vec<_>, CoachRefusal>>()?;

        let answered = steps.into_iter().map(|step| roadmap.answered(step, &self.fields));
        let answered: Vec<Json> = answered.collect();
        let entries = answered.iter().map(|step| PageEntry::made("steps", step.clone()));
        let entries = entries.collect();
        ReadPages::new(vec!["steps"], entries, Json::Array(answered.into()))
            .page(self.cursor, Some(self.tree))
    }
}

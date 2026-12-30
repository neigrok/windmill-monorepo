use std::cmp::Reverse;

use product_roadmap::ids::{StepId, TreeId};
use product_roadmap::time::EpochMillis;
use sync_core::json::{Json, ObjectBuilder};

use crate::coach::input::CallInput;
use crate::coach::pages::{PageEntry, ReadPages};
use crate::coach::refusal::CoachRefusal;
use crate::coach::standing::StandingRoadmaps;

// The steps that are done, the last done first and those without a date at the end.
pub struct GetProgress<'c> {
    tree: &'c str,
    cursor: Option<&'c str>,
}

impl<'c> GetProgress<'c> {
    pub fn new(input: CallInput<'c>) -> Result<GetProgress<'c>, CoachRefusal> {
        Ok(GetProgress {
            tree: input.text("treeId")?,
            cursor: input.optional_text("cursor")?,
        })
    }

    pub fn answer(
        &self,
        roadmaps: &StandingRoadmaps,
        about: Option<TreeId>,
    ) -> Result<Json, CoachRefusal> {
        let roadmap = roadmaps.open(self.tree, about)?;

        let mut completed: Vec<(&StepId, Option<EpochMillis>)> =
            roadmap.completions().iter().map(|(step, &at)| (step, at)).collect();
        completed.sort_by_key(|&(step, at)| (Reverse(at), step));

        let read = completed.iter().map(|(step, _)| Json::String(step.as_str().into()));
        let read = Json::Array(read.collect());
        let entries = completed.into_iter().map(|(step, at)| {
            let line = ObjectBuilder::new().str("id", step.as_str());
            let line = match at {
                Some(at) => line.count("at", at.millis()),
                None => line.json("at", Json::Null),
            };
            PageEntry::made("completed", line.object())
        });
        ReadPages::new(vec!["completed"], entries.collect(), read)
            .page(self.cursor, Some(self.tree))
    }
}

use product_roadmap::reads::graph::StepState;
use product_roadmap::records::Step;
use sync_core::json::{Json, ObjectBuilder};

use crate::coach::input::CallInput;
use crate::coach::pages::{PageEntry, ReadPages};
use crate::coach::refusal::{CoachRefusal, RefusalCode};
use crate::coach::standing::{RoadmapCopy, StandingRoadmaps};
use crate::coach::standing_roadmap::KnownState;
use crate::list::Listing;

// Every roadmap of the person's own, with how far each is and what can be done next in it.
pub struct ListTrees<'c> {
    cursor: Option<&'c str>,
}

impl<'c> ListTrees<'c> {
    const FRONTIER_SHOWN: usize = 10;

    pub fn new(input: CallInput<'c>) -> Result<ListTrees<'c>, CoachRefusal> {
        let cursor = input.optional_text("cursor")?;

        Ok(ListTrees { cursor })
    }

    // Until the whole list is here nothing is answered, so that no roadmap goes unnamed.
    pub fn answer(&self, roadmaps: &StandingRoadmaps) -> Result<Json, CoachRefusal> {
        if !roadmaps.is_whole() {
            return Err(CoachRefusal::new(RefusalCode::RoadmapUnavailable));
        }

        let listings = roadmaps.listings();
        let read = listings.iter().map(|listed| Json::String(listed.tree().text().into()));
        let read = Json::Array(read.collect());
        let entries = listings
            .iter()
            .map(|listed| PageEntry::made("trees", ListTrees::row(roadmaps, listed)));
        ReadPages::new(vec!["trees"], entries.collect(), read).page(self.cursor, None)
    }

    // One still on its way is named as far as it is known, and nothing is said of its steps.
    fn row(roadmaps: &StandingRoadmaps, listed: &Listing) -> Json {
        let id = listed.tree().text();
        let row = ObjectBuilder::new().str("id", &id);
        let Ok(roadmap) = roadmaps.open(&id, None) else {
            let title = roadmaps.copy(listed.tree()).and_then(RoadmapCopy::title);
            return row
                .str_or_null("title", listed.title().or(title))
                .json("counts", Json::Null)
                .json("frontier", Json::Null)
                .json("lastCompletedAt", Json::Null)
                .object();
        };

        let next = roadmap.in_order().into_iter();
        let available = KnownState::Is(StepState::Available);
        let next = next.filter(|step| roadmap.state(step) == Some(available));
        let next = next.filter_map(|step| roadmap.roadmap().step(step)).map(Step::label);
        let next = next.take(ListTrees::FRONTIER_SHOWN).map(|label| Json::String(label.into()));

        let row = row
            .str_or_null("title", listed.title())
            .json("counts", roadmap.counts(roadmap.graph().steps()))
            .json("frontier", Json::Array(next.collect()));
        match roadmap.completions().values().flatten().max() {
            Some(at) => row.count("lastCompletedAt", at.millis()).object(),
            None => row.json("lastCompletedAt", Json::Null).object(),
        }
    }
}

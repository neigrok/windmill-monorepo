use std::collections::BTreeSet;

use device_kit::draft::Draft;
use device_kit::picture_row::PictureRow;
use product_roadmap::ids::TreeId;
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, RoadmapAct};
use crate::coach::records::chat_drafts::{Chat, ChatDrafts};
use crate::coach::records::coach_reading::CoachReading;
use crate::drawn::RoadmapScope;
use crate::errors::ActError;
use crate::reading::RoadmapReading;

// Lets go of what was typed about a roadmap that another device deleted, once the person's whole list is here. About somebody else's it stays while a conversation about it does.
#[derive(Clone)]
pub struct ForgetChatDrafts;

impl ForgetChatDrafts {
    pub fn decision(
        &self,
        drafts: &[(String, ChatDrafts)],
        spoken_of: &BTreeSet<TreeId>,
    ) -> Decision<()> {
        let mut standing: BTreeSet<String> =
            spoken_of.iter().map(|&tree| Chat::new(Some(tree), None).row_key()).collect();
        standing.insert(Chat::new(None, None).row_key());

        let (kept, gone): (Vec<_>, Vec<_>) =
            drafts.iter().partition(|(key, _)| standing.contains(key));
        let named: BTreeSet<String> =
            kept.iter().flat_map(|(_, drafts)| drafts.pictures()).collect();
        let draft = gone.iter().fold(Draft::new(), |draft, (key, drafts)| {
            let pictures = drafts.pictures().into_iter();
            let pictures = pictures.filter(|picture| !named.contains(picture));
            pictures.fold(draft.with_device_row(key, None), |draft, picture| {
                draft.with_device_row(&PictureRow::key(&picture), None)
            })
        });

        let written = (!gone.is_empty()).then_some((RoadmapScope::Account, draft));
        Decision::new((), written)
    }
}

impl RoadmapAct for ForgetChatDrafts {
    type Made = ();

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<()>, ActError> {
        let mut reading = RoadmapReading::new(desk.store())?;
        let mut reading = CoachReading::new(&mut reading);
        let drafts = reading.every_draft()?;
        if drafts.is_empty() || !reading.has_caught_up()? {
            return Ok(Decision::new((), None));
        }

        let spoken_of = reading.spoken_of()?;
        Ok(self.decision(&drafts, &spoken_of))
    }
}

use std::collections::BTreeSet;

use device_kit::draft::Draft;
use device_kit::picture_row::PictureRow;
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, RoadmapAct};
use crate::coach::records::coach_reading::CoachReading;
use crate::drawn::RoadmapScope;
use crate::errors::ActError;
use crate::reading::RoadmapReading;

// Lets go of the pictures nothing names any more, once all the person has is here: until then a message that names one may be on its way. It makes known which went.
#[derive(Clone)]
pub struct SweepPictures;

impl SweepPictures {
    pub fn decision(
        &self,
        kept: Vec<String>,
        named: &BTreeSet<String>,
        has_caught_up: bool,
    ) -> Decision<Vec<String>> {
        let stray = kept.into_iter().filter(|picture| has_caught_up && !named.contains(picture));
        let stray: Vec<String> = stray.collect();
        let draft = stray.iter().fold(Draft::new(), |draft, picture| {
            draft.with_device_row(&PictureRow::key(picture), None)
        });

        let written = (!stray.is_empty()).then_some((RoadmapScope::Account, draft));
        Decision::new(stray, written)
    }
}

impl RoadmapAct for SweepPictures {
    type Made = Vec<String>;

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<Self::Made>, ActError> {
        let mut reading = RoadmapReading::new(desk.store())?;
        let mut reading = CoachReading::new(&mut reading);
        let kept = reading.rows(PictureRow::KIND)?;
        let kept =
            kept.iter().filter_map(|row| PictureRow::picture(row.row_key())).map(str::to_owned);
        let kept = kept.collect();
        let drafts = reading.every_draft()?;
        let named = reading.named_pictures(&drafts)?;

        Ok(self.decision(kept, &named, reading.has_caught_up()?))
    }
}

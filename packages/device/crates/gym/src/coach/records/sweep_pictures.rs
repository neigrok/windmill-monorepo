use device_coach::changes::Changes;
use std::collections::BTreeSet;

use device_coach::picture::PictureRow;
use device_kit::draft::Draft;
use sync_replica_sqlite::function::WritingDesk;

use crate::coach::records::act::{CoachAct, Decision};
use crate::coach::records::coach_reading::CoachReading;
use crate::errors::ReadError;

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
        Decision::new(stray, draft)
    }
}

impl CoachAct for SweepPictures {
    type Made = Vec<String>;

    const CHANGES: Changes = Changes::Product;

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<Self::Made>, ReadError> {
        let mut reading = CoachReading::new(desk.store())?;
        let kept = reading.kept_pictures()?;
        let named = reading.named_pictures(None)?;
        let has_caught_up = reading.has_caught_up()?;

        Ok(self.decision(kept, &named, has_caught_up))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_nobody_names_stays_until_everything_the_person_has_is_here() {
        let named = BTreeSet::from(["named".to_owned()]);
        let swept = |has_caught_up| {
            let kept = vec!["named".to_owned(), "stray".to_owned()];
            let decision = SweepPictures.decision(kept, &named, has_caught_up);
            let (swept, draft) = decision.into_parts();
            assert_eq!(swept.is_empty(), draft.is_empty());
            swept
        };

        assert_eq!(swept(false), [""; 0]);
        assert_eq!(swept(true), ["stray"]);
    }
}

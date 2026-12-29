use std::collections::BTreeSet;

use device_kit::draft::Draft;
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, RoadmapAct};
use crate::coach::proposals::replaced_words::ReplacedWords;
use crate::coach::records::coach_reading::CoachReading;
use crate::drawn::RoadmapScope;
use crate::errors::ActError;
use crate::reading::RoadmapReading;

// Lets go of the words that an Apply took the place of once nothing shows its proposal any more: its conversation or its roadmap was deleted, here or on another device. Until all the person has is here, a proposal may only be on its way.
#[derive(Clone)]
pub struct ForgetReplacedWords;

impl ForgetReplacedWords {
    pub fn decision(
        &self,
        kept: Vec<String>,
        shown: &BTreeSet<String>,
        has_caught_up: bool,
    ) -> Decision<()> {
        let stray: Vec<String> =
            kept.into_iter().filter(|key| has_caught_up && !shown.contains(key)).collect();

        let draft = stray.iter().fold(Draft::new(), |draft, key| draft.with_device_row(key, None));
        let written = (!stray.is_empty()).then_some((RoadmapScope::Account, draft));
        Decision::new((), written)
    }
}

impl RoadmapAct for ForgetReplacedWords {
    type Made = ();

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<()>, ActError> {
        let mut reading = RoadmapReading::new(desk.store())?;
        let mut coach = CoachReading::new(&mut reading);
        let kept = coach.rows(ReplacedWords::KIND)?;
        let kept: Vec<String> = kept.iter().map(|row| row.row_key().to_owned()).collect();

        let mut shown = BTreeSet::new();
        for proposal in kept.iter().filter_map(|key| ReplacedWords::proposal(key)) {
            if coach.shows_proposal(&proposal)? {
                shown.insert(ReplacedWords::key(&proposal));
            }
        }
        Ok(self.decision(kept, &shown, coach.has_caught_up()?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_words_stay_until_all_the_person_has_is_here_to_say_that_nothing_shows_them() {
        let is_written = |shown: &[&str], has_caught_up: bool| {
            let kept = vec!["replaced:first".to_owned()];
            let shown = shown.iter().map(|&key| key.to_owned()).collect();
            let decision = ForgetReplacedWords.decision(kept, &shown, has_caught_up);

            decision.into_parts().1.is_some()
        };

        assert!(!is_written(&[], false));
        assert!(!is_written(&["replaced:first"], true));
        assert!(is_written(&[], true));
    }
}

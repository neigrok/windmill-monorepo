use sync_core::json::{Json, ObjectBuilder};

use crate::coach::answer::CoachAnswer;
use crate::coach::documents::program::ProgramDocument;
use crate::coach::refusal::Unanswered;
use crate::coach::standing_gym::StandingGym;

// What the person asked Coach to keep in mind, what matters most first.
pub struct ListNotes;

impl ListNotes {
    pub fn answer(&self, gym: &StandingGym<'_>) -> Result<CoachAnswer, Unanswered> {
        let stored = gym.stored_notes()?;
        let notes = gym.notes()?;

        let notes = notes.iter().map(|note| {
            let position = stored.iter().position(|held| held.id() == note.id());
            ProgramDocument::note(note, position.unwrap_or_default()).object()
        });
        let told = ObjectBuilder::new().json("notes", Json::Array(notes.collect()));
        Ok(CoachAnswer::new(told.object()))
    }
}

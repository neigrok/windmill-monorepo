use device_kit::draft::{Draft, RecordWrite};
use product_gym::errors::{RecordRef, Refusal};
use product_gym::ids::NoteId;
use product_gym::intent::Named;
use sync_core::id::RecordId;
use sync_core::json::ObjectBuilder;

use crate::coach::answer::CoachAnswer;
use crate::coach::input::CallInput;
use crate::coach::refusal::{CoachRefusal, Unanswered};
use crate::coach::standing_gym::StandingGym;
use crate::records::{GymScope, StoredRecord};

// A note goes at once, and no Undo holds it. One that is gone already is done with, and one there never was is refused, so Coach never says that it deleted it.
pub struct DeleteNote {
    note: NoteId,
}

impl DeleteNote {
    pub fn new(input: CallInput<'_>) -> Result<DeleteNote, CoachRefusal> {
        let note = NoteId::new(input.text("id")?).map_err(|_| CoachRefusal::Refused)?;

        Ok(DeleteNote { note })
    }

    pub fn answer(&self, gym: &StandingGym<'_>) -> Result<CoachAnswer, Unanswered> {
        let id = self.note.as_str();
        match gym.made(GymScope::NOTE, id, StoredRecord::note)? {
            Named::Alive(_) | Named::Dead => {}
            Named::Unknown | Named::Foreign => {
                let named = RecordRef::Note(self.note.clone());
                return Err(Refusal::UnknownRecord(named).into());
            }
        }

        let told = ObjectBuilder::new().bool("deleted", true).str("noteId", id);
        let answer = CoachAnswer::new(told.object());
        if gym.notes()?.iter().all(|note| note.id() != &self.note) {
            return Ok(answer);
        }

        let deletion = RecordWrite::delete(GymScope::NOTE, RecordId::named(id));
        Ok(answer.with_change(Draft::new().with(deletion)))
    }
}

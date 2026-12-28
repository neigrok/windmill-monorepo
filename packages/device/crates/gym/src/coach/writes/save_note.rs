use device_kit::draft::{Draft, RecordWrite};
use product_gym::coach::CreatedKind;
use product_gym::commands::save_note::{SaveNote as NewNote, Saved};
use product_gym::ids::NoteId;
use product_gym::intent::Named;
use product_gym::note::Note;
use sync_core::id::RecordId;
use sync_core::json::Json;
use sync_core::order_key::OrderKey;

use crate::coach::answer::CoachAnswer;
use crate::coach::documents::program::ProgramDocument;
use crate::coach::input::CallInput;
use crate::coach::refusal::{CoachRefusal, Unanswered};
use crate::coach::standing_gym::StandingGym;
use crate::errors::Unreadable;
use crate::records::{GymScope, StoredRecord};

// Something to keep in mind, below every note there is. One that stands under the call's id, or says the same, is the answer.
pub struct SaveNote {
    asked: NewNote,
}

impl SaveNote {
    pub fn new(input: CallInput<'_>) -> Result<SaveNote, CoachRefusal> {
        let id = NoteId::new(input.text("id")?).map_err(|_| CoachRefusal::InvalidArguments)?;

        let asked = NewNote::new(id, input.text("title")?, input.text("body")?);
        Ok(SaveNote {
            asked: asked.map_err(|_| CoachRefusal::InvalidArguments)?,
        })
    }

    pub fn answer(&self, gym: &StandingGym<'_>) -> Result<CoachAnswer, Unanswered> {
        let id = self.asked.id();
        let notes = gym.stored_notes()?;
        let held = gym.made(GymScope::NOTE, id.as_str(), StoredRecord::note)?;
        if let Named::Alive(_) = held {
            let standing = Saved::standing(&notes, id)?;
            return Ok(CoachAnswer::new(ProgramDocument::saved(&standing)));
        }

        // A note from before places were kept has none, and stands above every one that does.
        let last = match notes.last().map(Note::order).filter(|order| !order.is_empty()) {
            Some(order) => {
                Some(OrderKey::new(order).map_err(|_| Unreadable::new(GymScope::NOTE, "ord"))?)
            }
            None => None,
        };
        let order = OrderKey::after(last.as_ref());
        let saved = self.asked.run(&held, &notes, order.as_str())?;

        let answer = CoachAnswer::new(ProgramDocument::saved(&saved));
        if !saved.is_new() {
            return Ok(answer);
        }
        let below = notes.last().map(|last| RecordId::named(last.id().as_str()));
        let note = saved.note();
        let write =
            RecordWrite::create_in(GymScope::NOTE, RecordId::named(id.as_str()), "ord", below)
                .with_value("title", Json::String(note.title().as_str().into()))
                .with_value("body", Json::String(note.body().into()));
        Ok(answer.with_write(CreatedKind::Note, id.as_str(), Draft::new().with(write)))
    }
}

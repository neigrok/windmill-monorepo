use device_kit::draft::{Draft, RecordWrite};
use product_gym::commands::edit_note::EditNote as NewWords;
use product_gym::ids::NoteId;
use product_gym::intent::Named;
use product_gym::values::Name;
use sync_core::id::RecordId;
use sync_core::json::Json;

use crate::coach::answer::CoachAnswer;
use crate::coach::documents::program::ProgramDocument;
use crate::coach::input::CallInput;
use crate::coach::refusal::{CoachRefusal, Unanswered};
use crate::coach::standing_gym::StandingGym;
use crate::records::GymScope;

// New words for a note the person sees, in the place it has.
pub struct EditNote {
    asked: NewWords,
}

impl EditNote {
    pub fn new(input: CallInput<'_>) -> Result<EditNote, CoachRefusal> {
        let title = input.optional_text("title")?;
        let body = input.optional_text("body")?;
        let id = NoteId::new(input.text("id")?).map_err(|_| CoachRefusal::Refused)?;

        let asked = NewWords::new(id, title, body);
        Ok(EditNote {
            asked: asked.map_err(|_| CoachRefusal::InvalidArguments)?,
        })
    }

    pub fn answer(&self, gym: &StandingGym<'_>) -> Result<CoachAnswer, Unanswered> {
        let shown = gym.notes()?.into_iter().find(|note| note.id() == self.asked.id());
        let shown = shown.map_or(Named::Unknown, Named::Alive);
        let edit = self.asked.run(&shown, &gym.stored_notes()?)?;

        let answer = CoachAnswer::new(ProgramDocument::note(edit.note(), edit.position()).object());
        if edit.changes_nothing() {
            return Ok(answer);
        }

        let title = edit.title().map(Name::as_str).map(|title| ("title", title));
        let body = edit.body().map(|body| ("body", body));
        let words: Vec<(&str, &str)> = title.into_iter().chain(body).collect();
        let fields: Vec<&str> = words.iter().map(|(field, _)| *field).collect();

        let id = RecordId::named(self.asked.id().as_str());
        let update = RecordWrite::update(GymScope::NOTE, id.clone());
        let update = words.into_iter().fold(update, |update, (field, text)| {
            update.with_value(field, Json::String(text.into()))
        });
        // It fails where the words read otherwise by the time the account takes them.
        let draft = Draft::new().guarding(GymScope::NOTE, &id, &fields).with(update);
        Ok(answer.with_change(draft))
    }
}

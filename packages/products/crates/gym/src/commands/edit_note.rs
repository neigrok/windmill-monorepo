use crate::errors::{RecordRef, Refusal, ValueError};
use crate::ids::NoteId;
use crate::intent::Named;
use crate::note::Note;
use crate::values::{EnteredText, Name, Words};

// New words an agent asks for in a note there is. What it leaves out stays, and so does the note's place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditNote {
    id: NoteId,
    title: Option<Name>,
    body: Option<Words>,
}

// The same edit over the note it met: the words that are new to it, and its place on the page, the first of them at 0.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteEdit {
    note: Note,
    position: usize,
    title: Option<Name>,
    body: Option<Words>,
}

impl NoteEdit {
    // As the edit leaves it.
    pub fn note(&self) -> &Note {
        &self.note
    }

    pub fn position(&self) -> usize {
        self.position
    }

    pub fn title(&self) -> Option<&Name> {
        self.title.as_ref()
    }

    pub fn body(&self) -> Option<&str> {
        self.body.as_ref().map(Words::as_str)
    }

    pub fn changes_nothing(&self) -> bool {
        self.title.is_none() && self.body.is_none()
    }
}

impl EditNote {
    pub fn new(
        id: NoteId,
        title: Option<&str>,
        body: Option<&str>,
    ) -> Result<EditNote, ValueError> {
        if title.is_none() && body.is_none() {
            return Err(ValueError::EditEmpty);
        }

        let title = title
            .map(|title| EnteredText::new(title).within_chars("a note's title", Note::TITLE_CHARS))
            .transpose()?;
        let body = body
            .map(|body| EnteredText::new(body).within_bytes("a note's body", Note::BODY_BYTES))
            .transpose()?;

        Ok(EditNote {
            id,
            title: title.map(|title| Name::new(title.as_str())),
            body: body.map(EnteredText::into_words),
        })
    }

    pub fn id(&self) -> &NoteId {
        &self.id
    }

    // `notes` are all the account holds, in the page's order.
    pub fn run(&self, held: &Named<Note>, notes: &[Note]) -> Result<NoteEdit, Refusal> {
        let named = RecordRef::Note(self.id.clone());
        let note = held.standing(named.clone())?;
        let Some(position) = notes.iter().position(|note| note.id() == &self.id) else {
            return Err(Refusal::RecordDead(named));
        };

        let title = self.title.clone().filter(|title| title != note.title());
        let body = self.body.clone().filter(|body| body.as_str() != note.body());
        Ok(NoteEdit {
            note: note.edited(title.as_ref(), body.as_ref()),
            position,
            title,
            body,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(text: &str) -> NoteId {
        NoteId::new(text).unwrap()
    }

    fn note(at: usize, body: &str) -> Note {
        Note::new(
            id(&format!("note-{at:04}")),
            Name::new(&format!("Goal {at}")),
            body.to_owned(),
            format!("a{at}"),
        )
    }

    #[test]
    fn an_edit_changes_what_it_says_alone_and_the_note_keeps_its_place() {
        let notes = [note(0, "Squat more"), note(1, "Bench more")];
        let run = |body: &str| {
            let edit = EditNote::new(id("note-0001"), Some("Goal 1"), Some(body)).unwrap();
            edit.run(&Named::Alive(notes[1].clone()), &notes).unwrap()
        };

        let changed = run(" Bench 100 kg ");
        assert_eq!(changed.note(), &note(1, "Bench 100 kg"));
        assert_eq!(
            (changed.position(), changed.title(), changed.body()),
            (1, None, Some("Bench 100 kg"))
        );

        let same = run("Bench more");
        assert_eq!(same.note(), &notes[1]);
        assert!(same.changes_nothing());
    }

    #[test]
    fn an_edit_that_says_nothing_or_too_much_is_refused_and_so_is_one_of_a_note_that_is_gone() {
        let refused = [
            EditNote::new(id("note-0001"), None, None),
            EditNote::new(id("note-0001"), Some(" "), None),
            EditNote::new(id("note-0001"), None, Some(&"x".repeat(501))),
        ];
        assert_eq!(
            refused.map(|answer| answer.unwrap_err().to_string()),
            [
                "an edit names what it changes, and this one names nothing",
                "a note's title is 1 to 60 characters, and this one is 0",
                "a note's body is 0 to 500 bytes, and this one is 501",
            ]
        );

        let edit = EditNote::new(id("note-0001"), Some("Goal"), None).unwrap();
        let named = || RecordRef::Note(id("note-0001"));
        assert_eq!(
            [Named::Dead, Named::Unknown].map(|held| edit.run(&held, &[])),
            [
                Err(Refusal::RecordDead(named())),
                Err(Refusal::UnknownRecord(named())),
            ]
        );
    }
}

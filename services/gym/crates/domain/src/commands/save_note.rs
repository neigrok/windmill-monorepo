use crate::errors::{RecordRef, Refusal, ValueError};
use crate::ids::NoteId;
use crate::intent::Named;
use crate::note::Note;
use crate::values::{EnteredText, Name};

// The note that holds a saved text, and its place on the page as it was saved, the first of them at 0.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotePlace {
    note: NoteId,
    position: usize,
}

impl NotePlace {
    pub fn new(note: NoteId, position: usize) -> NotePlace {
        NotePlace { note, position }
    }

    pub fn note(&self) -> &NoteId {
        &self.note
    }

    pub fn position(&self) -> usize {
        self.position
    }
}

// What the first save under an id came to, and whether it said what this one says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FirstSave {
    place: NotePlace,
    is_same_text: bool,
}

impl FirstSave {
    pub fn new(place: NotePlace, is_same_text: bool) -> FirstSave {
        FirstSave {
            place,
            is_same_text,
        }
    }
}

// The answer to a save, and the note to write for it where none said so already.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Saved {
    place: NotePlace,
    created: Option<Note>,
}

impl Saved {
    pub fn new(place: NotePlace, created: Option<Note>) -> Saved {
        Saved { place, created }
    }

    pub fn place(&self) -> &NotePlace {
        &self.place
    }

    pub fn created(&self) -> Option<&Note> {
        self.created.as_ref()
    }
}

// A note an agent asks to keep, under the id it minted. A note that says the same already is the answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaveNote {
    id: NoteId,
    title: Name,
    body: String,
}

impl SaveNote {
    pub fn new(id: NoteId, title: &str, body: &str) -> Result<SaveNote, ValueError> {
        let title = EnteredText::new(title).within_chars("a note's title", Note::TITLE_CHARS)?;
        let body = EnteredText::new(body).within_bytes("a note's body", Note::BODY_BYTES)?;

        Ok(SaveNote {
            id,
            title: Name::new(title.as_str()),
            body: body.into_text(),
        })
    }

    pub fn id(&self) -> &NoteId {
        &self.id
    }

    pub fn title(&self) -> &Name {
        &self.title
    }

    pub fn body(&self) -> &str {
        &self.body
    }

    // `notes` are all the account holds, in the page's order, and `order` the key after the last of them.
    pub fn run(
        &self,
        first: Option<&FirstSave>,
        held: &Named<Note>,
        notes: &[Note],
        order: &str,
    ) -> Result<Saved, Refusal> {
        let named = RecordRef::Note(self.id.clone());

        // A save sent again gets its first answer, even after the person edited the note or deleted it.
        if let Some(first) = first {
            return match first.is_same_text {
                true => Ok(Saved::new(first.place.clone(), None)),
                false => Err(Refusal::IdTaken(named)),
            };
        }

        let note = Note::new(
            self.id.clone(),
            self.title.clone(),
            self.body.clone(),
            order.to_owned(),
        );
        held.holds(named, &note, Note::says_the_same_as)?;

        let standing = notes.iter().position(|held| held.says_the_same_as(&note));
        if let Some(at) = standing {
            let place = NotePlace::new(notes[at].id().clone(), at);
            return Ok(Saved::new(place, None));
        }
        if notes.len() >= Note::MOST {
            return Err(Refusal::NotesFull { count: notes.len() });
        }
        let place = NotePlace::new(note.id().clone(), notes.len());
        Ok(Saved::new(place, Some(note)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(text: &str) -> NoteId {
        NoteId::new(text).unwrap()
    }

    fn note(at: usize) -> Note {
        let title = Name::new(&format!("Goal {at}"));
        Note::new(
            id(&format!("note-{at:04}")),
            title,
            "Squat more".to_owned(),
            format!("a{at}"),
        )
    }

    fn save(title: &str) -> SaveNote {
        SaveNote::new(id("note-new"), title, "Squat more").unwrap()
    }

    #[test]
    fn a_note_is_composed_and_trimmed_before_it_is_measured_and_a_body_may_be_empty() {
        let decomposed = "\u{a0}Cafe\u{301} \u{feff}";
        let saved = SaveNote::new(id("note-new"), decomposed, "\n").unwrap();
        assert_eq!((saved.title().as_str(), saved.body()), ("Caf\u{e9}", ""));

        let accents = "e\u{301}".repeat(60);
        assert!(SaveNote::new(id("note-new"), &accents, "").is_ok());

        let refused = [
            SaveNote::new(id("note-new"), "\u{3000}", ""),
            SaveNote::new(id("note-new"), &format!("{accents}!"), ""),
            SaveNote::new(id("note-new"), "Goal", &"\u{e9}".repeat(251)),
        ];
        assert_eq!(
            refused.map(|answer| answer.unwrap_err().to_string()),
            [
                "a note's title is 1 to 60 characters, and this one is 0",
                "a note's title is 1 to 60 characters, and this one is 61",
                "a note's body is 0 to 500 bytes, and this one is 502",
            ]
        );
    }

    #[test]
    fn a_new_note_lands_last_and_one_that_stands_already_answers_for_it() {
        let notes = [note(0), note(1)];
        let run = |save: SaveNote, held: Named<Note>| save.run(None, &held, &notes, "a2");

        let created = Note::new(
            id("note-new"),
            Name::new("New goal"),
            "Squat more".to_owned(),
            "a2".to_owned(),
        );
        let place = NotePlace::new(id("note-new"), 2);
        assert_eq!(
            run(save("New goal"), Named::Unknown),
            Ok(Saved::new(place, Some(created)))
        );
        let place = NotePlace::new(id("note-0001"), 1);
        assert_eq!(
            run(save("Goal 1"), Named::Unknown),
            Ok(Saved::new(place, None))
        );

        let named = RecordRef::Note(id("note-new"));
        let taken = Err(Refusal::IdTaken(named.clone()));
        assert_eq!(run(save("New goal"), Named::Alive(note(0))), taken);
        assert_eq!(run(save("New goal"), Named::Foreign), taken);
        assert_eq!(
            run(save("New goal"), Named::Dead),
            Err(Refusal::RecordDead(named))
        );
    }

    #[test]
    fn a_full_page_takes_no_new_note_but_still_answers_for_one_it_holds() {
        let notes: Vec<Note> = (0..Note::MOST).map(note).collect();

        let full = save("New goal").run(None, &Named::Unknown, &notes, "aA");
        assert_eq!(full, Err(Refusal::NotesFull { count: 10 }));

        let held = save("Goal 7").run(None, &Named::Unknown, &notes, "aA");
        let place = NotePlace::new(id("note-0007"), 7);
        assert_eq!(held, Ok(Saved::new(place, None)));
    }

    #[test]
    fn a_save_sent_again_gets_its_first_answer_after_the_note_was_deleted() {
        let place = NotePlace::new(id("note-new"), 4);
        let repeat = |is_same_text: bool| {
            let first = FirstSave::new(place.clone(), is_same_text);
            save("As first sent").run(Some(&first), &Named::Dead, &[note(0)], "a1")
        };

        assert_eq!(repeat(true), Ok(Saved::new(place.clone(), None)));
        let named = RecordRef::Note(id("note-new"));
        assert_eq!(repeat(false), Err(Refusal::IdTaken(named)));
    }
}

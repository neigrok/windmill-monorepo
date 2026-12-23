use crate::errors::{RecordRef, Refusal, ValueError};
use crate::ids::NoteId;
use crate::intent::Named;
use crate::note::Note;
use crate::values::{EnteredText, Name, Words};

// The note that holds a saved text, and its place on the page, the first of them at 0.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Saved {
    note: Note,
    position: usize,
    is_new: bool,
}

impl Saved {
    // A note that stands already, among all the account holds in the page's order.
    pub fn standing(notes: &[Note], id: &NoteId) -> Result<Saved, Refusal> {
        let Some(position) = notes.iter().position(|note| note.id() == id) else {
            return Err(Refusal::RecordDead(RecordRef::Note(id.clone())));
        };

        Ok(Saved {
            note: notes[position].clone(),
            position,
            is_new: false,
        })
    }

    pub fn created(note: Note, position: usize) -> Saved {
        Saved {
            note,
            position,
            is_new: true,
        }
    }

    pub fn note(&self) -> &Note {
        &self.note
    }

    pub fn position(&self) -> usize {
        self.position
    }

    pub fn is_new(&self) -> bool {
        self.is_new
    }
}

// A note an agent asks to keep, under the id it minted. A note that says the same already is the answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaveNote {
    id: NoteId,
    title: Name,
    body: Words,
}

impl SaveNote {
    pub fn new(id: NoteId, title: &str, body: &str) -> Result<SaveNote, ValueError> {
        let title = EnteredText::new(title).within_chars("a note's title", Note::TITLE_CHARS)?;
        let body = EnteredText::new(body).within_bytes("a note's body", Note::BODY_BYTES)?;

        Ok(SaveNote {
            id,
            title: Name::new(title.as_str()),
            body: body.into_words(),
        })
    }

    pub fn id(&self) -> &NoteId {
        &self.id
    }

    pub fn title(&self) -> &Name {
        &self.title
    }

    pub fn body(&self) -> &str {
        self.body.as_str()
    }

    // `notes` are all the account holds, in the page's order, and `order` the key after the last of them.
    pub fn run(&self, held: &Named<Note>, notes: &[Note], order: &str) -> Result<Saved, Refusal> {
        held.refuse_taken(RecordRef::Note(self.id.clone()))?;

        let note = Note::new(
            self.id.clone(),
            self.title.clone(),
            self.body().to_owned(),
            order.to_owned(),
        );
        if let Some(same) = notes.iter().find(|held| held.says_the_same_as(&note)) {
            return Saved::standing(notes, same.id());
        }
        if notes.len() >= Note::MOST {
            return Err(Refusal::NotesFull { count: notes.len() });
        }

        Ok(Saved::created(note, notes.len()))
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
        let run = |save: SaveNote, held: Named<Note>| save.run(&held, &notes, "a2");

        let created = Note::new(
            id("note-new"),
            Name::new("New goal"),
            "Squat more".to_owned(),
            "a2".to_owned(),
        );
        assert_eq!(
            run(save("New goal"), Named::Unknown),
            Ok(Saved::created(created, 2))
        );
        assert_eq!(
            run(save("Goal 1"), Named::Unknown),
            Saved::standing(&notes, &id("note-0001"))
        );

        let named = RecordRef::Note(id("note-new"));
        assert_eq!(
            run(save("New goal"), Named::Alive(note(0))),
            Err(Refusal::IdTaken(named))
        );
    }

    #[test]
    fn a_full_page_takes_no_new_note_but_still_answers_for_one_it_holds() {
        let notes: Vec<Note> = (0..Note::MOST).map(note).collect();

        let full = save("New goal").run(&Named::Unknown, &notes, "aA");
        assert_eq!(full, Err(Refusal::NotesFull { count: 10 }));

        let held = save("Goal 7").run(&Named::Unknown, &notes, "aA");
        assert_eq!(held, Saved::standing(&notes, &id("note-0007")));
    }
}

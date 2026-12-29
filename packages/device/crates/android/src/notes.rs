use std::sync::Arc;

use device_app::notes::TypedNote;
use device_gym::notes::{NoteField, Notes};
use device_kit::acts::Held;
use product_gym::ids::NoteId;
use product_gym::note::{Note, NoteText};

use crate::device::Device;
use crate::gym::{GymAnswerOut, MintedIdOut};
use crate::turn::{FailureOut, TurnOut};

// What is typed in a note's editor beside what a note may hold.
#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "NoteLength")]
pub struct NoteLengthOut {
    // What of the text counts: all of it, or what stands below its first line.
    pub bytes: u32,
    pub most: u32,
    // Whether a save would take it.
    pub fits: bool,
}

#[uniffi::export]
pub fn note_length(typed: String) -> Result<NoteLengthOut, FailureOut> {
    FailureOut::or_read("gym.note_length", || {
        let cut = NoteText::new(&typed);
        let title = NoteField::Title.length(cut.title());
        let body = NoteField::Body.length(cut.body());

        NoteLengthOut {
            bytes: body.typed() as u32,
            most: body.most() as u32,
            fits: title.fits() && body.fits(),
        }
    })
}

// An act is asked with the notes its screen shows.
#[uniffi::export]
impl Device {
    pub fn notes(&self) -> NotesReadOut {
        let (notes, turn) = self.0.notes();

        NotesReadOut {
            notes: notes.map(|notes| Arc::new(HeldNotes(notes))),
            turn: TurnOut::from(&turn),
        }
    }

    pub fn save_note(&self, notes: Arc<HeldNotes>, note: TypedNoteIn) -> GymAnswerOut {
        GymAnswerOut::or_mistaken("gym.save_note", || {
            Some(self.0.save_note(&notes.0, note.typed()?))
        })
    }

    // Below another note, or to the top where none is named.
    pub fn move_note(
        &self,
        notes: Arc<HeldNotes>,
        id: String,
        below: Option<String>,
    ) -> GymAnswerOut {
        GymAnswerOut::or_mistaken("gym.move_note", || {
            let id = NoteId::new(&id).ok()?;
            let below = match below {
                Some(below) => Some(NoteId::new(&below).ok()?),
                None => None,
            };

            Some(self.0.move_note(&notes.0, id, below))
        })
    }

    pub fn delete_note(&self, notes: Arc<HeldNotes>, id: String) -> GymAnswerOut {
        GymAnswerOut::or_mistaken("gym.delete_note", || {
            let id = NoteId::new(&id).ok()?;

            Some(self.0.delete_note(&notes.0, id))
        })
    }

    pub fn mint_note_id(&self, notes: Arc<HeldNotes>) -> MintedIdOut {
        let (id, turn) = self.0.mint_note_id(&notes.0);

        MintedIdOut {
            id: id.map(|id| id.as_str().to_owned()),
            turn: TurnOut::from(&turn),
        }
    }
}

#[derive(uniffi::Record)]
#[uniffi(name = "NotesRead")]
pub struct NotesReadOut {
    // None where they could not be read.
    pub notes: Option<Arc<HeldNotes>>,
    pub turn: TurnOut,
}

// The notes as they stood at one moment. They never change: after a change others are read.
#[derive(uniffi::Object)]
pub struct HeldNotes(Held<Notes>);

#[uniffi::export]
impl HeldNotes {
    // Whether every note is here. Until it is, nobody can say that there is none.
    pub fn is_whole(&self) -> Result<bool, FailureOut> {
        FailureOut::or_read("gym.notes_are_whole", || self.0.shown().is_whole())
    }

    // In the order they weigh with Coach.
    pub fn all(&self) -> Result<Vec<NoteOut>, FailureOut> {
        FailureOut::or_read("gym.all_notes", || {
            self.0.shown().all().iter().map(NoteOut::from).collect()
        })
    }

    // The most there may be.
    pub fn most(&self) -> Result<u32, FailureOut> {
        FailureOut::or_read("gym.most_notes", || Note::MOST as u32)
    }

    pub fn has_room(&self) -> Result<bool, FailureOut> {
        FailureOut::or_read("gym.notes_have_room", || self.0.shown().has_room())
    }
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "HeldNote")]
pub struct NoteOut {
    pub id: String,
    pub title: String,
    pub body: String,
    // The one text it is written as, which its editor opens with.
    pub text: String,
}

impl From<&Note> for NoteOut {
    fn from(note: &Note) -> Self {
        NoteOut {
            id: note.id().as_str().to_owned(),
            title: note.title().as_str().to_owned(),
            body: note.body().to_owned(),
            text: note.text(),
        }
    }
}

// A note as a person left its editor.
#[derive(uniffi::Record)]
#[uniffi(name = "TypedNote")]
pub struct TypedNoteIn {
    pub id: String,
    pub is_new: bool,
    pub text: String,
}

impl TypedNoteIn {
    fn typed(self) -> Option<TypedNote> {
        let note = TypedNote::new(NoteId::new(&self.id).ok()?, self.text);

        match self.is_new {
            true => Some(note),
            false => Some(note.edited()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gym::{GymEndOut, GymRefusalOut, RecordOut};
    use crate::testing::Folder;

    #[test]
    fn a_note_is_refused_by_what_is_wrong_with_it() {
        let folder = Folder::new("notes");
        let device = folder.device();
        let save = |id: &str, is_new: bool, text: &str| {
            let note = TypedNoteIn {
                id: id.to_owned(),
                is_new,
                text: text.to_owned(),
            };
            device.save_note(device.notes().notes.unwrap(), note).end
        };
        let refused = |refusal: GymRefusalOut| GymEndOut::Refused { refusal };

        assert_eq!(
            save("blank-note", true, "  "),
            refused(GymRefusalOut::NoteBlank)
        );
        let long = "a".repeat(501);
        assert_eq!(
            save("long-note", true, &long),
            refused(GymRefusalOut::CoachNoteTooLong)
        );
        let gone = GymRefusalOut::Gone {
            record: RecordOut::Note {
                id: "gone-note".to_owned(),
            },
        };
        assert_eq!(save("gone-note", false, "Big task"), refused(gone));
        assert_eq!(save("", true, "Big task"), GymEndOut::NotWritten);

        for number in 0..Note::MOST {
            assert_eq!(
                save(&format!("big-note-{number}"), true, "Big task"),
                GymEndOut::Done
            );
        }
        assert!(!device.notes().notes.unwrap().has_room().unwrap());
        assert_eq!(
            save("last-note", true, "Big task"),
            refused(GymRefusalOut::NotesFull)
        );
    }

    #[test]
    fn a_note_is_measured_by_what_a_save_counts() {
        let length = |typed: &str| note_length(typed.to_owned()).unwrap();
        let told = |bytes: u32, fits: bool| NoteLengthOut {
            bytes,
            most: 500,
            fits,
        };

        assert_eq!(length("  \n"), told(0, false));
        assert_eq!(length("Big task\nSmall task"), told(10, true));
        assert_eq!(length(&"a".repeat(500)), told(500, true));
        assert_eq!(length(&"a".repeat(501)), told(501, false));
        assert_eq!(length(&"é".repeat(251)), told(502, false));
    }
}

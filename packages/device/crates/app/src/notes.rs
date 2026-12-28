use device_gym::acts::GymAct;
use device_gym::errors::Refused;
use device_gym::notes::{NoteSave, Notes};
use device_kit::acts::Held;
use product_gym::errors::RecordRef;
use product_gym::ids::NoteId;

use crate::device::Device;
use crate::report::CallName;
use crate::turn::{Answer, Turn};

// A note as a person left its editor: one text.
#[derive(Clone, Debug)]
pub struct TypedNote {
    id: NoteId,
    is_new: bool,
    text: String,
}

impl TypedNote {
    pub fn new(id: NoteId, text: String) -> TypedNote {
        TypedNote {
            id,
            is_new: true,
            text,
        }
    }

    // One that stood among the notes its editor was opened over.
    pub fn edited(self) -> TypedNote {
        TypedNote {
            is_new: false,
            ..self
        }
    }

    fn save(self, notes: &Notes) -> Result<NoteSave, Refused> {
        if self.is_new {
            return Ok(NoteSave::typed(self.id, None, &self.text));
        }

        let Some(opened) = notes.find(&self.id).cloned() else {
            return Err(Refused::Gone(RecordRef::Note(self.id)));
        };
        Ok(NoteSave::typed(self.id, Some(opened), &self.text))
    }
}

// What a person wrote for Coach to remember. Each act is done on the notes it was asked from, and goes to nobody else's.
impl Device {
    // In the order they weigh with Coach, or none where they could not be read.
    pub fn notes(&self) -> (Option<Held<Notes>>, Turn) {
        self.gym.look(CallName::new("gym.notes"), |gym| {
            Ok(gym.notes()?.into_parts().0.ok())
        })
    }

    pub fn save_note(&self, notes: &Held<Notes>, typed: TypedNote) -> Answer<Refused> {
        self.gym.act(CallName::new("gym.save_note"), self.gym_plan(notes), || {
            typed.save(notes.shown()).map(GymAct::SaveNote)
        })
    }

    // Below another note, or to the top.
    pub fn move_note(
        &self,
        notes: &Held<Notes>,
        id: NoteId,
        below: Option<NoteId>,
    ) -> Answer<Refused> {
        self.gym.act(CallName::new("gym.move_note"), self.gym_plan(notes), || {
            Ok(GymAct::MoveNote(id, below))
        })
    }

    pub fn delete_note(&self, notes: &Held<Notes>, id: NoteId) -> Answer<Refused> {
        self.gym.act(
            CallName::new("gym.delete_note"),
            self.gym_plan(notes),
            || Ok(GymAct::DeleteNote(id)),
        )
    }

    pub fn mint_note_id(&self, notes: &Held<Notes>) -> (Option<NoteId>, Turn) {
        let plan = self.gym_plan(notes);

        self.gym.ask(CallName::new("gym.mint_note_id"), |gym| {
            gym.mint_note_id(plan)
        })
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::{env, fs, process};

    use device_kit::store::DataPlace;
    use sync_replica::instance::presence::Presence;

    use super::*;
    use crate::device::DeviceStart;
    use crate::turn::{End, Lane};

    struct Phone {
        root: PathBuf,
        device: Device,
    }

    impl Phone {
        fn new(test: &str) -> Phone {
            let root = env::temp_dir().join(format!("app_notes_{test}_{}", process::id()));
            fs::create_dir_all(&root).unwrap();

            let tables = Path::new("/usr/share/zoneinfo");
            let start = DeviceStart::new(Presence::new(true), "first boot", "1.0.0", tables);
            let device = Device::new(&DataPlace::new(&root, &root), &start);
            Phone { root, device }
        }

        fn notes(&self) -> Held<Notes> {
            let (notes, turn) = self.device.notes();
            assert_eq!(turn, Turn::default());
            notes.unwrap()
        }

        fn add(&self, text: &str) -> NoteId {
            let notes = self.notes();
            let id = self.device.mint_note_id(&notes).0.unwrap();
            let typed = TypedNote::new(id.clone(), text.to_owned());
            assert_eq!(self.device.save_note(&notes, typed), written());
            id
        }

        fn told(&self) -> Vec<(String, String)> {
            let notes = self.notes();
            let notes = notes.shown().all().iter();
            notes.map(|note| (note.title().as_str().to_owned(), note.body().to_owned())).collect()
        }
    }

    impl Drop for Phone {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    fn written() -> Answer<Refused> {
        Answer::new(End::Done(()), Turn::written(Lane::Gym))
    }

    fn unchanged() -> Answer<Refused> {
        Answer::new(End::Done(()), Turn::default())
    }

    fn refused(refused: Refused) -> Answer<Refused> {
        Answer::new(End::Refused(refused), Turn::default())
    }

    #[test]
    fn a_note_is_written_as_one_text_and_its_first_line_names_it() {
        let phone = Phone::new("written");
        let long_line = format!("{} last", "a".repeat(58));
        let id = phone.add(&long_line);
        let opened = phone.notes();
        let save = |text: &str| {
            let typed = TypedNote::new(id.clone(), text.to_owned()).edited();
            phone.device.save_note(&opened, typed)
        };
        let told = |title: &str, body: &str| vec![(title.to_owned(), body.to_owned())];
        let cut = format!("{}\u{2026}", "a".repeat(58));
        assert_eq!(phone.told(), told(&cut, &long_line));

        assert_eq!(opened.shown().find(&id).unwrap().text(), long_line);
        assert_eq!(save(&long_line), unchanged());
        assert_eq!(save("  "), refused(Refused::NoteTitle));
        let too_long = format!("Big note\n{}", "a".repeat(501));
        assert_eq!(save(&too_long), refused(Refused::NoteBody));

        assert_eq!(save("Big note\nBig words"), written());
        assert_eq!(phone.told(), told("Big note", "Big words"));

        // Its editor was opened before that.
        let stale = Refused::Stale(RecordRef::Note(id.clone()));
        assert_eq!(save("Small note"), refused(stale));
    }

    #[test]
    fn a_note_whose_title_an_agent_wrote_in_two_lines_stays_until_its_text_changes() {
        let phone = Phone::new("agent");
        let id = NoteId::new("agent-note").unwrap();
        let title = "Big\nday";
        let save = NoteSave::create(id.clone(), title, "Big words");
        let plan = phone.device.gym_plan(&phone.notes());
        let made = phone.device.gym.act(CallName::new("gym.test"), plan, || {
            Ok(GymAct::SaveNote(save))
        });
        assert_eq!(made, written());

        let notes = phone.notes();
        let text = notes.shown().find(&id).unwrap().text();
        let typed = |text: String| TypedNote::new(id.clone(), text).edited();
        assert_eq!(phone.device.save_note(&notes, typed(text)), unchanged());
        assert_eq!(phone.told(), [(title.to_owned(), "Big words".to_owned())]);
        let changed = phone.device.save_note(&notes, typed("Big note\nBig words".to_owned()));
        assert_eq!(changed, written());
        assert_eq!(
            phone.told(),
            [("Big note".to_owned(), "Big words".to_owned())]
        );
    }

    #[test]
    fn notes_are_moved_and_deleted_and_there_are_ten_at_most() {
        let phone = Phone::new("moved");
        let first = phone.add("First note");
        let second = phone.add("Second note");
        let titles =
            || phone.told().into_iter().map(|(title, _)| title).collect::<Vec<String>>().join(", ");

        let shown = phone.notes();
        let move_note = |id: &NoteId, below: Option<&NoteId>| {
            phone.device.move_note(&shown, id.clone(), below.cloned())
        };
        assert_eq!(move_note(&second, None), written());
        assert_eq!(titles(), "Second note, First note");
        assert_eq!(move_note(&second, Some(&first)), written());
        assert_eq!(titles(), "First note, Second note");

        assert_eq!(phone.device.delete_note(&shown, first.clone()), written());
        assert_eq!(phone.device.delete_note(&shown, first.clone()), unchanged());
        assert_eq!(titles(), "Second note");
        let gone = Refused::Gone(RecordRef::Note(first.clone()));
        let late = TypedNote::new(first, "Big note".to_owned()).edited();
        assert_eq!(phone.device.save_note(&phone.notes(), late), refused(gone));

        for number in 2..=10 {
            phone.add(&format!("Note {number}"));
        }
        let full = phone.notes();
        assert!(!full.shown().has_room());
        let id = phone.device.mint_note_id(&full).0.unwrap();
        let one_more = TypedNote::new(id, "Last note".to_owned());
        assert_eq!(
            phone.device.save_note(&full, one_more),
            refused(Refused::NotesFull)
        );
    }
}

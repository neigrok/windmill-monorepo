use std::ops::RangeInclusive;

use device_kit::acts::Held;
use device_kit::draft::{Draft, RecordWrite};
use product_gym::errors::RecordRef;
use product_gym::ids::NoteId;
use product_gym::note::{Note, NoteText};
use product_gym::values::EnteredText;
use sync_core::id::RecordId;
use sync_core::json::Json;
use sync_replica::queries::binding::BindingQuery;
use sync_replica::views::view::ViewKind;
use sync_replica_sqlite::errors::TurnError;
use sync_replica_sqlite::function::{LentStore, ReadingFunction};

use crate::errors::{ReadError, Refused, Unreadable};
use crate::records::{GymScope, StoredRecord};

// What a person wrote for Coach, in the order it weighs with Coach.
#[derive(Clone, Debug, PartialEq)]
pub struct Notes {
    all: Vec<Note>,
    is_whole: bool,
}

impl Notes {
    pub fn new(mut all: Vec<Note>, is_whole: bool) -> Notes {
        order::sort_by(&mut all, Note::compare_place);

        Notes { all, is_whole }
    }

    pub fn read(store: &mut LentStore<'_, '_>, kind: ViewKind) -> Result<Notes, ReadError> {
        let gym = GymScope::new()?;
        let notes = gym.read_all(store, kind, GymScope::NOTE, StoredRecord::note)?;

        Ok(Notes::new(notes, gym.is_whole(store)?))
    }

    // Whether every note is here. Until it is, nobody can say that there is none.
    pub fn is_whole(&self) -> bool {
        self.is_whole
    }

    pub fn all(&self) -> &[Note] {
        &self.all
    }

    pub fn find(&self, id: &NoteId) -> Option<&Note> {
        self.all.iter().find(|note| note.id() == id)
    }

    pub fn has_room(&self) -> bool {
        self.all.len() < Note::MOST
    }

    // One that is not shown is deleted already.
    pub fn deletion(&self, id: &NoteId) -> Option<Draft> {
        self.find(id)?;

        let deletion = RecordWrite::delete(GymScope::NOTE, RecordId::named(id.as_str()));
        Some(Draft::new().with(deletion))
    }
}

// The notes as the phone draws them, with whose they are.
#[derive(Clone)]
pub struct ReadNotes;

impl ReadingFunction for ReadNotes {
    type Answer = Result<Held<Notes>, Unreadable>;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Self::Answer, TurnError> {
        let binding = store.read(&BindingQuery)?;
        let notes = Notes::read(store, ViewKind::Drawn);

        ReadError::answered(notes.map(|notes| Held::new(binding, notes)))
    }
}

// The notes in the write's own turn: as they are drawn, and as they stand without what may still be undone.
#[derive(Debug)]
pub struct HeldNotes {
    drawn: Notes,
    stored: Notes,
}

impl HeldNotes {
    pub fn new(drawn: Notes, stored: Notes) -> HeldNotes {
        HeldNotes { drawn, stored }
    }

    pub fn read(store: &mut LentStore<'_, '_>) -> Result<HeldNotes, ReadError> {
        Ok(HeldNotes {
            drawn: Notes::read(store, ViewKind::Drawn)?,
            stored: Notes::read(store, ViewKind::Stored)?,
        })
    }

    pub fn drawn(&self) -> &Notes {
        &self.drawn
    }

    // A note goes below another one or to the top. Where it stands there already, nothing is written.
    pub fn placing(&self, id: &NoteId, below: Option<&NoteId>) -> Result<Option<Draft>, Refused> {
        let gone = |id: &NoteId| Refused::Gone(RecordRef::Note(id.clone()));
        let shown = self.drawn.all();
        let place = shown.iter().position(|note| note.id() == id).ok_or_else(|| gone(id))?;
        if let Some(below) = below.filter(|below| self.stored.find(below).is_none()) {
            return Err(gone(below));
        }

        let above = place.checked_sub(1).and_then(|above| shown.get(above)).map(Note::id);
        if below == Some(id) || below == above {
            return Ok(None);
        }

        let record = |id: &NoteId| RecordId::named(id.as_str());
        let placed = RecordWrite::place(GymScope::NOTE, record(id), "ord", below.map(record));
        Ok(Some(Draft::new().with(placed)))
    }
}

// What is typed in a field beside what the field takes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypedLength {
    typed: usize,
    bounds: RangeInclusive<usize>,
}

impl TypedLength {
    pub fn new(typed: usize, bounds: RangeInclusive<usize>) -> TypedLength {
        TypedLength { typed, bounds }
    }

    pub fn typed(&self) -> usize {
        self.typed
    }

    pub fn most(&self) -> usize {
        *self.bounds.end()
    }

    pub fn fits(&self) -> bool {
        self.bounds.contains(&self.typed)
    }
}

// What a person changes of a note, in the order a refusal names them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteField {
    Title,
    Body,
}

impl NoteField {
    fn all() -> [NoteField; 2] {
        [NoteField::Title, NoteField::Body]
    }

    // How long what is typed would be once it is kept, by the measure a save is held to.
    pub fn length(self, typed: &str) -> TypedLength {
        let entered = EnteredText::new(typed);
        let entered = entered.as_str();

        match self {
            NoteField::Title => TypedLength::new(entered.chars().count(), Note::TITLE_CHARS),
            NoteField::Body => TypedLength::new(entered.len(), Note::BODY_BYTES),
        }
    }

    fn name(self) -> &'static str {
        match self {
            NoteField::Title => "title",
            NoteField::Body => "body",
        }
    }

    fn text(self, note: &Note) -> &str {
        match self {
            NoteField::Title => note.title().as_str(),
            NoteField::Body => note.body(),
        }
    }

    fn entered(self, typed: &str) -> Result<EnteredText, Refused> {
        let entered = EnteredText::new(typed);

        match self {
            NoteField::Title => entered
                .within_chars("a note's title", Note::TITLE_CHARS)
                .map_err(|_| Refused::NoteTitle),
            NoteField::Body => entered
                .within_bytes("a note's body", Note::BODY_BYTES)
                .map_err(|_| Refused::NoteBody),
        }
    }
}

// A note as its editor was opened, none for a new one, beside what the person typed.
#[derive(Clone, Debug, PartialEq)]
pub struct NoteSave {
    id: NoteId,
    opened: Option<Note>,
    title: String,
    body: String,
}

impl NoteSave {
    pub fn create(id: NoteId, title: &str, body: &str) -> NoteSave {
        NoteSave {
            id,
            opened: None,
            title: title.to_owned(),
            body: body.to_owned(),
        }
    }

    pub fn edit(opened: Note, title: &str, body: &str) -> NoteSave {
        NoteSave {
            id: opened.id().clone(),
            opened: Some(opened),
            title: title.to_owned(),
            body: body.to_owned(),
        }
    }

    // The one text a note is written as, over the note its editor was opened with. One that is left as it was changes nothing, however it would be cut today.
    pub fn typed(id: NoteId, opened: Option<Note>, text: &str) -> NoteSave {
        let cut = NoteText::new(text);

        match opened {
            Some(opened) if opened.text() == text => {
                let title = opened.title().as_str().to_owned();
                let body = opened.body().to_owned();
                NoteSave::edit(opened, &title, &body)
            }
            Some(opened) => NoteSave::edit(opened, cut.title(), cut.body()),
            None => NoteSave::create(id, cut.title(), cut.body()),
        }
    }

    // None where it changes nothing. A new note goes below every other one.
    pub fn draft(&self, notes: &HeldNotes) -> Result<Option<Draft>, Refused> {
        let Some(opened) = &self.opened else {
            return self.creation(notes).map(Some);
        };
        let Some(stored) = notes.drawn.find(&self.id).and(notes.stored.find(&self.id)) else {
            return Err(Refused::Gone(RecordRef::Note(self.id.clone())));
        };

        let mut changed: Vec<(NoteField, EnteredText)> = Vec::new();
        for field in NoteField::all() {
            if self.entry(field) == field.text(opened) {
                continue;
            }

            let entered = field.entered(self.entry(field))?;
            if entered.as_str() != field.text(stored) {
                changed.push((field, entered));
            }
        }
        if changed.iter().any(|(field, _)| field.text(stored) != field.text(opened)) {
            return Err(Refused::Stale(RecordRef::Note(self.id.clone())));
        }
        if changed.is_empty() {
            return Ok(None);
        }

        let record = RecordId::named(self.id.as_str());
        let guarded: Vec<&str> = changed.iter().map(|(field, _)| field.name()).collect();
        let update = RecordWrite::update(GymScope::NOTE, record.clone());
        let update = changed.iter().fold(update, |update, (field, entered)| {
            update.with_value(field.name(), Json::String(entered.as_str().into()))
        });
        Ok(Some(
            Draft::new().guarding(GymScope::NOTE, &record, &guarded).with(update),
        ))
    }

    fn creation(&self, notes: &HeldNotes) -> Result<Draft, Refused> {
        if notes.stored.find(&self.id).is_some() {
            return Err(Refused::Taken(RecordRef::Note(self.id.clone())));
        }

        let title = NoteField::Title.entered(&self.title)?;
        let body = NoteField::Body.entered(&self.body)?;
        if !notes.stored.has_room() {
            return Err(Refused::NotesFull);
        }

        let last = notes.stored.all().last().map(|note| RecordId::named(note.id().as_str()));
        let record = RecordId::named(self.id.as_str());
        let created = RecordWrite::create_in(GymScope::NOTE, record, "ord", last)
            .with_value("title", Json::String(title.as_str().into()))
            .with_value("body", Json::String(body.as_str().into()));
        Ok(Draft::new().with(created))
    }

    fn entry(&self, field: NoteField) -> &str {
        match field {
            NoteField::Title => &self.title,
            NoteField::Body => &self.body,
        }
    }
}

#[cfg(test)]
mod tests {
    use product_gym::values::Name;

    use super::*;
    use crate::cases::{Case, CaseFile};

    #[test]
    fn a_form_counts_what_is_typed_as_a_save_will() {
        let told = |field: NoteField, typed: &str| {
            let length = field.length(typed);
            assert_eq!(length.fits(), field.entered(typed).is_ok(), "{typed}");
            (length.typed(), length.most(), length.fits())
        };

        assert_eq!(told(NoteField::Title, " cafe\u{301} \n"), (4, 60, true));
        assert_eq!(told(NoteField::Title, "  "), (0, 60, false));
        assert_eq!(told(NoteField::Title, &"é".repeat(61)), (61, 60, false));
        assert_eq!(told(NoteField::Body, " cafe\u{301} \n"), (5, 500, true));
        assert_eq!(told(NoteField::Body, ""), (0, 500, true));
        assert_eq!(told(NoteField::Body, &"é".repeat(250)), (500, 500, true));
        assert_eq!(told(NoteField::Body, &"é".repeat(251)), (502, 500, false));
    }

    #[test]
    fn a_note_is_moved_as_the_shared_cases_say() {
        let file = CaseFile::new(include_str!(
            "../../../../api-contract/gym/domain/notes-actions.json"
        ));

        let mut answered = 0;
        for case in file.cases() {
            let asked = case.asked();
            match case.verb() {
                "MoveNote" => {
                    let id =
                        |member: &str| Case::text(asked, member).map(|id| NoteId::new(id).unwrap());
                    let moved = case.held_notes().placing(&id("id").unwrap(), id("below").as_ref());
                    case.assert_decided(
                        moved
                            .map_err(|refused| Case::workout_refusal("note", "note0002", &refused)),
                    );
                }
                // Coach's to make, and its own test answers them.
                "SaveNoteCall" => continue,
                other => panic!("{}: nothing here answers {other}", case.name()),
            }
            answered += 1;
        }

        assert_eq!(answered, 9);
    }

    fn note(id: &str, title: &str, order: &str) -> Note {
        let id = NoteId::new(id).unwrap();
        Note::new(
            id,
            Name::new(title),
            "Old words".to_owned(),
            order.to_owned(),
        )
    }

    #[test]
    fn an_edited_note_writes_what_was_typed_and_judges_nothing_that_was_left_alone() {
        let long = "a".repeat(61);
        let opened = note("note0001", &long, "a0");
        let held = |stored: &Note| {
            let notes = Notes::new(vec![stored.clone()], true);
            HeldNotes::new(notes.clone(), notes)
        };
        let save = |title: &str, body: &str| NoteSave::edit(opened.clone(), title, body);

        let record = RecordId::named("note0001");
        let update = RecordWrite::update(GymScope::NOTE, record.clone())
            .with_value("body", Json::String("New words".into()));
        let expected = Draft::new().guarding(GymScope::NOTE, &record, &["body"]).with(update);
        let drafted = save(&long, " New words ").draft(&held(&opened)).unwrap().unwrap();
        assert_eq!(format!("{drafted:?}"), format!("{expected:?}"));

        assert!(save(&long, "Old words ").draft(&held(&opened)).unwrap().is_none());
        let refused = |title: &str, body: &str, stored: &Note| {
            save(title, body).draft(&held(stored)).unwrap_err()
        };
        assert_eq!(refused(" ", "New words", &opened), Refused::NoteTitle);
        assert_eq!(refused(&long, &"é".repeat(251), &opened), Refused::NoteBody);

        let deleting = HeldNotes::new(
            Notes::new(vec![], true),
            Notes::new(vec![opened.clone()], true),
        );
        let gone = Refused::Gone(RecordRef::Note(opened.id().clone()));
        assert_eq!(save("New title", "").draft(&deleting).unwrap_err(), gone);
        assert!(deleting.drawn().deletion(opened.id()).is_none());
        let itself = held(&opened).placing(opened.id(), Some(opened.id()));
        assert!(itself.unwrap().is_none());

        let retitled = note("note0001", "Other title", "a0");
        let stale = Refused::Stale(RecordRef::Note(opened.id().clone()));
        assert_eq!(refused("New title", "Old words", &retitled), stale);
        assert!(save("Other title", "Old words").draft(&held(&retitled)).unwrap().is_none());
        assert!(save(&long, "New words").draft(&held(&retitled)).unwrap().is_some());
    }

    #[test]
    fn a_new_note_goes_below_the_others_and_a_deleted_one_still_takes_its_room() {
        let notes: Vec<Note> = (0..10)
            .map(|place| {
                note(
                    &format!("note000{place}"),
                    "Small note",
                    &format!("a{place}"),
                )
            })
            .collect();
        let new = NoteSave::create(NoteId::new("note0010").unwrap(), " Big note ", "");

        let nine = Notes::new(notes[..9].to_vec(), true);
        let record = RecordId::named("note0010");
        let below = Some(RecordId::named("note0008"));
        let created = RecordWrite::create_in(GymScope::NOTE, record, "ord", below)
            .with_value("title", Json::String("Big note".into()))
            .with_value("body", Json::String("".into()));
        let drafted = new.draft(&HeldNotes::new(nine.clone(), nine.clone())).unwrap().unwrap();
        assert_eq!(
            format!("{drafted:?}"),
            format!("{:?}", Draft::new().with(created))
        );

        let ten = Notes::new(notes, true);
        let deleting = HeldNotes::new(nine, ten);
        assert_eq!(new.draft(&deleting).unwrap_err(), Refused::NotesFull);

        let again = NoteSave::create(NoteId::new("note0009").unwrap(), "Big note", "");
        let taken = Refused::Taken(RecordRef::Note(NoteId::new("note0009").unwrap()));
        assert_eq!(again.draft(&deleting).unwrap_err(), taken);
    }
}

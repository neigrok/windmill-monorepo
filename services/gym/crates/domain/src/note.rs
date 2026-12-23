use crate::ids::NoteId;
use crate::time::EpochMillis;
use crate::values::Name;

// Something the lifter wants Coach to remember.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    id: NoteId,
    title: Name,
    body: String,
    order: String,
    updated_at: Option<EpochMillis>,
}

impl Note {
    pub fn new(id: NoteId, title: Name, body: String, order: String) -> Note {
        Note {
            id,
            title,
            body,
            order,
            updated_at: None,
        }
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

    // Its order key among the notes, which a move alone changes.
    pub fn order(&self) -> &str {
        &self.order
    }

    pub fn updated_at(&self) -> Option<EpochMillis> {
        self.updated_at
    }

    pub fn says_the_same_as(&self, other: &Note) -> bool {
        self.title == other.title && self.body == other.body
    }

    pub fn with_updated_at(self, updated_at: EpochMillis) -> Note {
        Note {
            updated_at: Some(updated_at),
            ..self
        }
    }
}

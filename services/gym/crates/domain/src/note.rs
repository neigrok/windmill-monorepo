use std::cmp::Ordering;
use std::ops::RangeInclusive;

use crate::ids::NoteId;
use crate::time::EpochMillis;
use crate::values::{Name, Words};

// Something the lifter wants Coach to remember.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    id: NoteId,
    title: Name,
    body: Words,
    order: String,
    updated_at: Option<EpochMillis>,
}

impl Note {
    pub const MOST: usize = 10;
    pub const TITLE_CHARS: RangeInclusive<usize> = 1..=60;
    pub const BODY_BYTES: RangeInclusive<usize> = 0..=500;

    pub fn new(id: NoteId, title: Name, body: String, order: String) -> Note {
        Note {
            id,
            title,
            body: Words::new(body),
            order,
            updated_at: None,
        }
    }

    // The page's order: a note from before keys were kept has none, and stands before every one that does.
    pub fn compare_place(&self, other: &Note) -> Ordering {
        self.order.cmp(&other.order).then_with(|| self.id.cmp(&other.id))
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

    // As an edit leaves it: what the edit does not say stays, and so does its place.
    pub fn edited(&self, title: Option<&Name>, body: Option<&Words>) -> Note {
        Note {
            title: title.unwrap_or(&self.title).clone(),
            body: body.unwrap_or(&self.body).clone(),
            ..self.clone()
        }
    }

    pub fn with_updated_at(self, updated_at: EpochMillis) -> Note {
        Note {
            updated_at: Some(updated_at),
            ..self
        }
    }
}

use sync_core::id::GestureId;
use sync_core::jcs::Canonical;

use crate::errors::BodyError;
use crate::model::outbox_entry::LocalId;
use crate::store::body::Body;
use crate::store::entity::{Stored, StoredRecord};
use crate::store::key::{Key, SearchKey, Table};

// A body its type does not read, as stored: never guessed at, repaired or deleted alone. Its table's holder says what follows.
#[derive(Clone, Debug, PartialEq)]
pub struct Unread {
    key: Key,
    // The canonical text an entity of another build wrote: bytes that are not one are no body to keep.
    text: Canonical,
    error: BodyError,
}

impl Unread {
    pub fn new(key: Key, text: Canonical, error: BodyError) -> Self {
        Self { key, text, error }
    }

    // What a body its type did not read is kept as: the bytes as stored, where they are canonical text. A fault of its key is no body of this build to keep.
    pub fn kept(body: &Body, error: BodyError) -> Result<Self, BodyError> {
        if error.key_fault().is_some() {
            return Err(error);
        }

        let text = body.canonical()?;
        Ok(Self::new(body.key().clone(), text, error))
    }

    pub fn key(&self) -> &Key {
        &self.key
    }

    pub fn text(&self) -> &Canonical {
        &self.text
    }

    pub fn error(&self) -> &BodyError {
        &self.error
    }

    pub fn table(&self) -> Table {
        self.key.table()
    }
}

impl Stored for Unread {
    // The same bytes, found by the one thing a key tells by itself: the gesture id its entry, notice or Undo record is named by.
    fn stored(&self) -> Vec<StoredRecord> {
        let key = &self.key;
        let named = key.text(1, "what its replica names the record by").ok();
        let of_local_id =
            |text: &str| LocalId::parse(text).map(|local_id| local_id.gesture().clone());

        let gesture = match key.table() {
            Table::OutboxEntry => named.and_then(of_local_id),
            Table::Notice => named.and_then(|id| id.strip_prefix("notice:")).and_then(of_local_id),
            Table::ReversibleAct | Table::InverseRequest | Table::CancellationReceipt => {
                named.map(GestureId::new)
            }
            Table::DeviceMeta
            | Table::ReplicaMeta
            | Table::ConfirmedRow
            | Table::SpentId
            | Table::CursorRec
            | Table::KnownScope
            | Table::DeviceRow => None,
        };
        let search_keys = gesture.iter().map(SearchKey::gesture).collect();

        let body = Body::new(self.key.clone(), self.text.clone());
        vec![StoredRecord::new(body, search_keys)]
    }
}

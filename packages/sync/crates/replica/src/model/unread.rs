use std::borrow::Cow;

use sync_core::id::GestureId;
use sync_core::jcs::Canonical;

use crate::errors::BodyError;
use crate::model::outbox_entry::LocalId;
use crate::store::body::Body;
use crate::store::entity::{Stored, StoredRecord};
use crate::store::key::{Handle, Key, SearchKey, Table};

// A body its type does not read, as stored: never guessed at, repaired or deleted alone. Its table's holder says what follows.
#[derive(Clone, Debug, PartialEq)]
pub struct Unread {
    // The canonical text an entity of another build wrote, or of a record that hides itself alone whatever bytes its key holds.
    body: Body,
    error: BodyError,
}

impl Unread {
    pub fn new(key: Key, text: Canonical, error: BodyError) -> Self {
        let body = Body::new(key, text);
        Self { body, error }
    }

    // What a body its type did not read is kept as: the bytes as stored. A fault of its key is no body of this build to keep, and neither are bytes that are not canonical text, which no entity wrote. A notice, a device row and a confirmed row are kept whatever their bytes are: the first two hide themselves alone, and the last is held by the server, so no reading of their store ends at them.
    pub fn kept(body: &Body, error: BodyError) -> Result<Self, BodyError> {
        if error.key_fault().is_some() {
            return Err(error);
        }
        match body.key().table() {
            Table::Notice | Table::DeviceRow | Table::ConfirmedRow => {}
            Table::DeviceMeta
            | Table::ReplicaMeta
            | Table::SpentId
            | Table::CursorRec
            | Table::KnownScope
            | Table::OutboxEntry
            | Table::ReversibleAct
            | Table::InverseRequest
            | Table::CancellationReceipt => {
                body.canonical()?;
            }
        }

        let body = body.clone();
        Ok(Self { body, error })
    }

    // The same bytes among another replica's, which reads them no better.
    pub fn moved_to(self, handle: &Handle) -> Self {
        let key = self.body.key().under(handle);
        Self {
            body: Body::stored(key, self.body.bytes()),
            ..self
        }
    }

    pub fn key(&self) -> &Key {
        self.body.key()
    }

    // What its replica names the record by, where its table's keys name one so: an entry by its local id, a notice and an Undo record by their ids.
    pub fn named(&self) -> Option<Cow<'_, str>> {
        self.body.key().text(1, "what its replica names the record by").ok()
    }

    // The canonical text it was stored as. A record whose bytes are no such text has none: the canonical device has no form for it.
    pub fn text(&self) -> Option<Canonical> {
        self.body.canonical().ok()
    }

    pub fn error(&self) -> &BodyError {
        &self.error
    }

    pub fn table(&self) -> Table {
        self.body.key().table()
    }
}

impl Stored for Unread {
    // The same bytes, found by the one thing a key tells by itself: the gesture id its entry, notice or Undo record is named by.
    fn stored(&self) -> Vec<StoredRecord> {
        let key = self.body.key();
        let named = self.named();
        let named = named.as_deref();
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

        vec![StoredRecord::new(self.body.clone(), search_keys)]
    }
}

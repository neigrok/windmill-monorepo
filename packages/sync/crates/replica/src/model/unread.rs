use sync_core::id::GestureId;

use crate::errors::BodyError;
use crate::model::outbox_entry::LocalId;
use crate::store::batch::{Stored, StoredRecord};
use crate::store::body::Body;
use crate::store::key::{SearchKey, Table};

// A body its type does not read, as stored: never guessed at, repaired or deleted alone. Its table's holder says what follows.
#[derive(Clone, Debug, PartialEq)]
pub struct Unread {
    body: Body,
    error: BodyError,
}

impl Unread {
    pub fn new(body: Body, error: BodyError) -> Self {
        Self { body, error }
    }

    pub fn body(&self) -> &Body {
        &self.body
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

        vec![StoredRecord::new(self.body.clone(), search_keys)]
    }
}

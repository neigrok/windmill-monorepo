use sync_core::id::{GestureId, RecordId, ScopeRef};
use sync_core::order_key::OrderKey;

use crate::store::key::{Handle, Key, KeyPart, Range, RowSet, SearchKey, Table};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Ascending,
    Descending,
}

// The records a decision names, each whole: by their keys, by a range of keys or by a range of search keys.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeySet {
    Keys(Vec<Key>),
    KeyRange { table: Table, range: Range },
    SearchRange { table: Table, range: Range },
}

impl KeySet {
    pub fn keys(keys: Vec<Key>) -> Self {
        Self::Keys(keys)
    }

    pub fn key_range(table: Table, range: Range) -> Self {
        Self::KeyRange { table, range }
    }

    pub fn search_range(table: Table, within: SearchKey) -> Self {
        let range = Range::new(within.parts().to_vec());
        Self::SearchRange { table, range }
    }

    // Every body of one table, whichever replica's: what a whole device is read by.
    pub fn table(table: Table) -> Self {
        Self::key_range(table, Range::new(Vec::new()))
    }

    // Every row of a row set, which is what a scope's rows are deleted by.
    pub fn row_set(row_set: &RowSet) -> Self {
        Self::key_range(Table::ConfirmedRow, Range::new(row_set.parts()))
    }

    // Every body a replica keeps in one table: what a discard deletes without reading.
    pub fn replica(table: Table, handle: &Handle) -> Self {
        Self::key_range(table, Range::new(vec![KeyPart::text(handle.as_str())]))
    }

    // The members of a list, confirmed or queued, whose keys are greater than an anchor's, or all of them from the top.
    pub fn list(table: Table, list: SearchKey, above: Option<&OrderKey>) -> Self {
        let range = Range::new(list.parts().to_vec());
        let range = match above {
            Some(anchor) => range.after(vec![KeyPart::text(anchor.as_str())]),
            None => range,
        };
        Self::SearchRange { table, range }
    }

    // The confirmed rows of one type that name a parent.
    pub fn children(row_set: &RowSet, child_type: &str, parent: &RecordId) -> Self {
        Self::search_range(
            Table::ConfirmedRow,
            SearchKey::parent(row_set, child_type, parent),
        )
    }

    // The entries whose writing names or refers to a record, whichever scope they write: a referrer may be in another.
    pub fn touching(handle: &Handle, type_name: &str, id: &RecordId) -> Self {
        let touching = SearchKey::touching(handle, type_name, id);
        Self::search_range(Table::OutboxEntry, touching)
    }

    // The entries that write a scope: by their intent, or by a prediction of their command.
    pub fn touching_scope(handle: &Handle, scope: &ScopeRef) -> Self {
        Self::search_range(Table::OutboxEntry, SearchKey::written(handle, scope))
    }

    // The entries of one state, as they were committed.
    pub fn standing(handle: &Handle, state: &str) -> Self {
        Self::search_range(Table::OutboxEntry, SearchKey::state(handle, state))
    }

    // The held entries whose deadline has come.
    pub fn due(handle: &Handle, now: u64) -> Self {
        let holds = SearchKey::holds(handle);
        let range = Range::new(holds.parts().to_vec()).through(vec![KeyPart::Number(now)]);
        Self::SearchRange {
            table: Table::OutboxEntry,
            range,
        }
    }

    // The bodies of one table that hold a gesture id, in any replica.
    pub fn gesture(table: Table, gesture: &GestureId) -> Self {
        Self::search_range(table, SearchKey::gesture(gesture))
    }

    // The acts that read a record before they wrote it: the preimages a receipt of that record moves.
    pub fn preimages(handle: &Handle, scope: &ScopeRef, type_name: &str, id: &RecordId) -> Self {
        let preimage = SearchKey::preimage(handle, scope, type_name, id);
        Self::search_range(Table::ReversibleAct, preimage)
    }

    // Whether a record of this key and these search keys is one it names.
    pub fn may_find(&self, key: &Key, search_keys: &[SearchKey]) -> bool {
        match self {
            Self::Keys(keys) => keys.contains(key),
            Self::KeyRange { table, range } => *table == key.table() && range.holds(key.parts()),
            Self::SearchRange { table, range } => {
                let mut held = search_keys.iter();
                *table == key.table() && held.any(|search_key| range.holds(search_key.parts()))
            }
        }
    }
}

// What a decision asks of the store: a key set, walked one way and no further than a limit. Only a read is walked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selection {
    key_set: KeySet,
    direction: Direction,
    limit: Option<usize>,
}

impl Selection {
    // Every record of a key set, upwards.
    pub fn new(key_set: KeySet) -> Self {
        Self {
            key_set,
            direction: Direction::Ascending,
            limit: None,
        }
    }

    // The first records of a range walked one way, where a limit counts each record once. A list of keys is asked whole.
    pub fn first(key_set: KeySet, limit: usize, direction: Direction) -> Self {
        match key_set {
            KeySet::Keys(_) => Self::new(key_set),
            KeySet::KeyRange { .. } | KeySet::SearchRange { .. } => Self {
                key_set,
                direction,
                limit: Some(limit),
            },
        }
    }

    pub fn key_set(&self) -> &KeySet {
        &self.key_set
    }

    pub fn direction(&self) -> Direction {
        self.direction
    }

    pub fn limit(&self) -> Option<usize> {
        self.limit
    }
}

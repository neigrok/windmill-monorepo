use std::collections::BTreeSet;

use sync_core::id::{GestureId, RecordId, ScopeRef};
use sync_core::order_key::OrderKey;

use crate::store::key::{Handle, Key, KeyPart, Range, RowSet, SearchKey, Table};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Ascending,
    Descending,
}

impl Direction {
    pub const ALL: [Self; 2] = [Self::Ascending, Self::Descending];

    pub fn name(self) -> &'static str {
        match self {
            Self::Ascending => "ascending",
            Self::Descending => "descending",
        }
    }

    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|direction| direction.name() == name)
    }
}

// The records a decision names, each whole: by their keys, by a range of keys or by a range of search keys. Keys named are a set: none is named twice, and asking whether one is named costs the logarithm of their number.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeySet {
    Keys(BTreeSet<Key>),
    KeyRange { table: Table, range: Range },
    SearchRange { table: Table, range: Range },
}

impl KeySet {
    pub fn keys(keys: BTreeSet<Key>) -> Self {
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
            Some(anchor) => range.with_after(vec![KeyPart::text(anchor.as_str())]),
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
        let range = Range::new(holds.parts().to_vec()).with_through(vec![KeyPart::Number(now)]);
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

    // Whether a record under this key may be one it names, as far as a key tells: a range of search keys names by what a body holds, so there only the table tells.
    pub fn may_hold(&self, key: &Key) -> bool {
        match self {
            Self::Keys(keys) => keys.contains(key),
            Self::KeyRange { table, range } => *table == key.table() && range.holds(key.parts()),
            Self::SearchRange { table, .. } => *table == key.table(),
        }
    }

    // Whether a record of this key and these search keys is one it names.
    pub fn may_find(&self, key: &Key, search_keys: &[SearchKey]) -> bool {
        match self {
            Self::Keys(_) | Self::KeyRange { .. } => self.may_hold(key),
            Self::SearchRange { range, .. } => {
                let mut held = search_keys.iter();
                self.may_hold(key) && held.any(|search_key| range.holds(search_key.parts()))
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

    // Whether a walk that met one key may meet another next. A range of keys is walked in their order, each key once; keys named come back in any order, and a range of search keys in the order of what its bodies hold, which no key tells.
    pub fn walks(&self, from: &Key, to: &Key) -> bool {
        match (&self.key_set, self.direction) {
            (KeySet::KeyRange { .. }, Direction::Ascending) => from < to,
            (KeySet::KeyRange { .. }, Direction::Descending) => from > to,
            (
                KeySet::Keys(_) | KeySet::SearchRange { .. },
                Direction::Ascending | Direction::Descending,
            ) => true,
        }
    }

    pub fn direction(&self) -> Direction {
        self.direction
    }

    pub fn limit(&self) -> Option<usize> {
        self.limit
    }
}

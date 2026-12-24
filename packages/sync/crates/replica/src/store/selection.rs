use sync_core::id::{GestureId, RecordId, ScopeRef};
use sync_core::order_key::OrderKey;

use crate::store::key::{Handle, Key, KeyPart, Range, RowSet, SearchKey, Table};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Ascending,
    Descending,
}

// How a range is walked and where the walk may stop: a limit counts records, each once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Walk {
    direction: Direction,
    limit: Option<usize>,
}

// What a decision asks of the store: bodies by their keys, or those of a range of keys or of search keys.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Selection {
    Keys(Vec<Key>),
    KeyRange {
        table: Table,
        range: Range,
        walk: Walk,
    },
    SearchRange {
        table: Table,
        range: Range,
        walk: Walk,
    },
}

impl Selection {
    const WHOLE: Walk = Walk {
        direction: Direction::Ascending,
        limit: None,
    };

    pub fn keys(keys: Vec<Key>) -> Self {
        Self::Keys(keys)
    }

    pub fn key_range(table: Table, range: Range) -> Self {
        let walk = Self::WHOLE;
        Self::KeyRange { table, range, walk }
    }

    pub fn search_range(table: Table, within: SearchKey) -> Self {
        let range = Range::new(within.parts().to_vec());
        let walk = Self::WHOLE;
        Self::SearchRange { table, range, walk }
    }

    // The first records of the same range walked one way: a list of keys is asked whole.
    pub fn first(self, limit: usize, direction: Direction) -> Self {
        let walk = Walk {
            direction,
            limit: Some(limit),
        };
        match self {
            Self::Keys(keys) => Self::Keys(keys),
            Self::KeyRange { table, range, .. } => Self::KeyRange { table, range, walk },
            Self::SearchRange { table, range, .. } => Self::SearchRange { table, range, walk },
        }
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
        let walk = Self::WHOLE;
        Self::SearchRange { table, range, walk }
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
        let walk = Self::WHOLE;
        Self::SearchRange {
            table: Table::OutboxEntry,
            range,
            walk,
        }
    }

    // The bodies of one table that hold a gesture id, in any replica.
    pub fn gesture(table: Table, gesture: &GestureId) -> Self {
        Self::search_range(table, SearchKey::gesture(gesture))
    }

    // Whether it may find a record of this key and these search keys: one it names or its range holds, whatever its limit.
    pub fn may_find(&self, key: &Key, search_keys: &[SearchKey]) -> bool {
        match self {
            Self::Keys(keys) => keys.contains(key),
            Self::KeyRange { table, range, .. } => {
                *table == key.table() && range.holds(key.parts())
            }
            Self::SearchRange { table, range, .. } => {
                let mut held = search_keys.iter();
                *table == key.table() && held.any(|search_key| range.holds(search_key.parts()))
            }
        }
    }

    pub fn limit(&self) -> Option<usize> {
        match self {
            Self::Keys(_) => None,
            Self::KeyRange { walk, .. } | Self::SearchRange { walk, .. } => walk.limit,
        }
    }

    pub fn direction(&self) -> Direction {
        match self {
            Self::Keys(_) => Direction::Ascending,
            Self::KeyRange { walk, .. } | Self::SearchRange { walk, .. } => walk.direction,
        }
    }

    // The same range walked the same way to its end.
    pub fn whole(&self) -> Self {
        let walk = Walk {
            direction: self.direction(),
            limit: None,
        };
        match self.clone() {
            Self::Keys(keys) => Self::Keys(keys),
            Self::KeyRange { table, range, .. } => Self::KeyRange { table, range, walk },
            Self::SearchRange { table, range, .. } => Self::SearchRange { table, range, walk },
        }
    }
}

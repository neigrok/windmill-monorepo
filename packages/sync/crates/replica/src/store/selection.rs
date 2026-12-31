use std::collections::BTreeSet;

use sync_core::id::{GestureId, RecordId, ScopeRef};
use sync_core::order_key::OrderKey;

use crate::store::key::{Handle, Key, KeyPart, Range, RowSet, SearchKey, Table};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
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
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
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
        let range = Range::search_keys(within);
        Self::SearchRange { table, range }
    }

    // Every body of one table, whichever replica's: what a whole device is read by.
    pub fn table(table: Table) -> Self {
        Self::key_range(table, Range::new(&[]))
    }

    // Every row of a row set, which is what a scope's rows are deleted by.
    pub fn row_set(row_set: &RowSet) -> Self {
        Self::key_range(Table::ConfirmedRow, Range::new(&row_set.parts()))
    }

    // Every row a replica holds of a scope, in whichever of its row sets.
    pub fn scope_rows(handle: &Handle, scope: &ScopeRef) -> Self {
        let within = [KeyPart::text(handle.as_str()), KeyPart::scope(scope)];
        Self::key_range(Table::ConfirmedRow, Range::new(&within))
    }

    pub fn scope_spent(handle: &Handle, scope: &ScopeRef) -> Self {
        let within = [KeyPart::text(handle.as_str()), KeyPart::scope(scope)];
        Self::key_range(Table::SpentId, Range::new(&within))
    }

    // The rows of one type in a row set. A row's key names its type after its row set, so they are one range of keys, which ends with the type's name whole: no row of a type that name begins is in it.
    pub fn typed_rows(row_set: &RowSet, type_name: &str) -> Self {
        let [handle, scope, generation] = row_set.parts();
        let within = [handle, scope, generation, KeyPart::text(type_name)];
        Self::key_range(Table::ConfirmedRow, Range::new(&within))
    }

    // The rows of one type in a row set whose ids begin with a text: ids of one type stand together in a row's key, so they are one range of keys.
    pub fn rows_beginning(row_set: &RowSet, type_name: &str, beginning: &str) -> Self {
        let [handle, scope, generation] = row_set.parts();
        let within = [handle, scope, generation, KeyPart::text(type_name)];
        let range = Range::new(&within).with_id_beginning(beginning);
        Self::key_range(Table::ConfirmedRow, range)
    }

    // The spent ids of one type in a scope that begin with a text.
    pub fn spent_beginning(
        handle: &Handle,
        scope: &ScopeRef,
        type_name: &str,
        beginning: &str,
    ) -> Self {
        let within = [
            KeyPart::text(handle.as_str()),
            KeyPart::scope(scope),
            KeyPart::text(type_name),
        ];
        let range = Range::new(&within).with_id_beginning(beginning);
        Self::key_range(Table::SpentId, range)
    }

    // Every body a replica keeps in one table: what a discard deletes without reading.
    pub fn replica(table: Table, handle: &Handle) -> Self {
        Self::key_range(table, Range::new(&[KeyPart::text(handle.as_str())]))
    }

    // All a replica keeps in every table, its own record too: what deletes it whole. No record of the device's own is in it.
    pub fn whole_replica(handle: &Handle) -> [Self; 11] {
        [
            Table::ReplicaMeta,
            Table::ConfirmedRow,
            Table::SpentId,
            Table::CursorRec,
            Table::KnownScope,
            Table::OutboxEntry,
            Table::Notice,
            Table::DeviceRow,
            Table::ReversibleAct,
            Table::InverseRequest,
            Table::CancellationReceipt,
        ]
        .map(|table| Self::replica(table, handle))
    }

    // What a replica followed of the server, of every tree and of every overlay of one: each table's keys name the scope after the handle, and no other scope's name begins so.
    pub fn followed_trees(handle: &Handle) -> Vec<Self> {
        let followed = |beginning: &str| {
            let within = Range::new(&[KeyPart::text(handle.as_str())]);
            let trees = within.with_text_beginning(beginning);
            Table::followed().map(|table| Self::key_range(table, trees.clone()))
        };

        ["tree/", "self/overlay/"].into_iter().flat_map(followed).collect()
    }

    // The device rows of one product, whatever kind each is of.
    pub fn product_rows(handle: &Handle, product: &str) -> Self {
        let within = [handle.as_str(), product].map(KeyPart::text);
        Self::key_range(Table::DeviceRow, Range::new(&within))
    }

    // The members of a list, confirmed or queued, whose keys are greater than an anchor's, or all of them from the top.
    pub fn list(table: Table, list: SearchKey, above: Option<&OrderKey>) -> Self {
        let range = Range::search_keys(list);
        let range = match above {
            Some(anchor) => range.with_after(&[KeyPart::text(anchor.as_str())]),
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

    // The entries that draw a record of one type and id, whichever scope it lives in and whichever they write.
    pub fn drawing(handle: &Handle, type_name: &str, id: &RecordId) -> Self {
        let drawing = SearchKey::drawing(handle, type_name, id);
        Self::search_range(Table::OutboxEntry, drawing)
    }

    // The entries that draw a record in the one scope it lives in: what a read of that record by its name asks of the queue.
    pub fn drawing_in(handle: &Handle, type_name: &str, id: &RecordId, scope: &ScopeRef) -> Self {
        let drawn = SearchKey::drawn(handle, type_name, id, scope);
        Self::search_range(Table::OutboxEntry, drawn)
    }

    // The entries that draw a record of one type, whichever scope each lives in: the queue's keys name a record's scope after its type and its id, so the walk says of each record it meets which scope that one is in.
    pub fn drawing_type(handle: &Handle, type_name: &str) -> Self {
        let drawing = SearchKey::drawing_type(handle, type_name);
        Self::search_range(Table::OutboxEntry, drawing)
    }

    // The entries that draw a record of one type whose id begins with a text, whichever scope each lives in: the queue's keys name a record's scope after its id.
    pub fn drawing_beginning(handle: &Handle, type_name: &str, beginning: &str) -> Self {
        let of_type = Range::search_keys(SearchKey::drawing_type(handle, type_name));
        Self::SearchRange {
            table: Table::OutboxEntry,
            range: of_type.with_id_beginning(beginning),
        }
    }

    // The entries that touch a record of one type and id, whichever scope it lives in: those that draw it and those that only refer to it.
    pub fn touching(handle: &Handle, type_name: &str, id: &RecordId) -> [Self; 2] {
        let touching = [
            SearchKey::drawing(handle, type_name, id),
            SearchKey::referring(handle, type_name, id),
        ];
        touching.map(|touching| Self::search_range(Table::OutboxEntry, touching))
    }

    // The entries that touch a record in the one scope it lives in.
    pub fn touching_in(
        handle: &Handle,
        type_name: &str,
        id: &RecordId,
        scope: &ScopeRef,
    ) -> [Self; 2] {
        let touched = [
            SearchKey::drawn(handle, type_name, id, scope),
            SearchKey::referred(handle, type_name, id, scope),
        ];
        touched.map(|touched| Self::search_range(Table::OutboxEntry, touched))
    }

    // The entries that touch a record of one type, whichever scope each lives in.
    pub fn touching_type(handle: &Handle, type_name: &str) -> [Self; 2] {
        let touching = [
            SearchKey::drawing_type(handle, type_name),
            SearchKey::referring_type(handle, type_name),
        ];
        touching.map(|touching| Self::search_range(Table::OutboxEntry, touching))
    }

    // The entries that write a scope: by their intent, or by a prediction of their command.
    pub fn touching_scope(handle: &Handle, scope: &ScopeRef) -> Self {
        Self::search_range(Table::OutboxEntry, SearchKey::written(handle, scope))
    }

    // Every entry at each scope it writes, scope by scope.
    pub fn writing(handle: &Handle) -> Self {
        let within = ["written", handle.as_str()].map(KeyPart::text);
        Self::SearchRange {
            table: Table::OutboxEntry,
            range: Range::new(&within),
        }
    }

    // The entries of one state, as they were committed.
    pub fn standing(handle: &Handle, state: &str) -> Self {
        Self::search_range(Table::OutboxEntry, SearchKey::state(handle, state))
    }

    // The entries of one state that were committed after another.
    pub fn standing_after(handle: &Handle, state: &str, commit_order: u64) -> Self {
        let standing = SearchKey::state(handle, state);
        let range = Range::search_keys(standing);
        Self::SearchRange {
            table: Table::OutboxEntry,
            range: range.with_after(&[KeyPart::Number(commit_order)]),
        }
    }

    // The held entries, as their deadlines come.
    pub fn deadlines(handle: &Handle) -> Self {
        Self::search_range(Table::OutboxEntry, SearchKey::holds(handle))
    }

    // The held entries whose deadline has come.
    pub fn due(handle: &Handle, now: u64) -> Self {
        let holds = SearchKey::holds(handle);
        let range = Range::search_keys(holds).with_through(&[KeyPart::Number(now)]);
        Self::SearchRange {
            table: Table::OutboxEntry,
            range,
        }
    }

    // A replica's notices, as they were written.
    pub fn notices(handle: &Handle) -> Self {
        Self::search_range(Table::Notice, SearchKey::positions(handle))
    }

    // A product's device rows of one kind.
    pub fn device_rows(handle: &Handle, product: &str, kind: &str) -> Self {
        Self::search_range(Table::DeviceRow, SearchKey::kind(handle, product, kind))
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

    // Whether it names a record by this key. A range of search keys names its records by what their bodies hold, so none by its key.
    pub fn holds(&self, key: &Key) -> bool {
        match self {
            Self::Keys(keys) => keys.contains(key),
            Self::KeyRange { table, range } => *table == key.table() && range.holds(key),
            Self::SearchRange { .. } => false,
        }
    }

    // Whether a walk of it meets a record of this key at this search key, which only a range of search keys does: a record of its table, at a search key the range holds.
    pub fn meets(&self, search_key: &SearchKey, key: &Key) -> bool {
        match self {
            Self::Keys(_) | Self::KeyRange { .. } => false,
            Self::SearchRange { table, range } => *table == key.table() && range.meets(search_key),
        }
    }

    // Whether a record of this key and these search keys is one it names.
    pub fn may_find(&self, key: &Key, search_keys: &[SearchKey]) -> bool {
        let mut held = search_keys.iter();
        self.holds(key) || held.any(|search_key| self.meets(search_key, key))
    }
}

// What a decision asks of the store: a key set, walked one way and no further than a limit. Only a read is walked.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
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

    // The first of a range walked one way, where a limit counts what the walk meets: each record once, and under a range of search keys a record at each search key it holds there. A list of keys is asked whole.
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

    // Whether a walk that met one key may meet another next. A range of keys is walked in their order, each key once; keys named come back in any order, and so do the keys of what a range of search keys meets, which `walks_at` orders.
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

    // Whether a walk over search keys that met a record at one may meet a record at another next: in the order of the search keys, and under one search key of the records' own keys, as an index keeps its entries. So no entry is met twice.
    pub fn walks_at(&self, from: (&SearchKey, &Key), to: (&SearchKey, &Key)) -> bool {
        match self.direction {
            Direction::Ascending => from < to,
            Direction::Descending => from > to,
        }
    }

    pub fn direction(&self) -> Direction {
        self.direction
    }

    pub fn limit(&self) -> Option<usize> {
        self.limit
    }
}

#[cfg(test)]
mod tests {
    use sync_core::id::ReplicaId;

    use super::*;
    use crate::model::confirmed_row::ConfirmedRow;

    // A slice asks a range which keys it holds, and a store walks between the range's two bounds: both find the same.
    #[test]
    fn the_rows_of_a_type_are_one_range_of_keys_that_brings_no_row_of_a_type_its_name_begins() {
        let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
        let scope = ScopeRef::new("self/probe").unwrap();
        let current = RowSet::new(handle.clone(), scope.clone(), 0);
        let staging = RowSet::new(handle, scope, 1);

        // A thread named `s` beside the type `threads`, a type whose name `thread` ends, and a thread a boot staged.
        let rows = [
            (&current, "threa", "ds"),
            (&current, "thread", "big_talk"),
            (&current, "thread", "s"),
            (&current, "threads", ""),
            (&current, "threads", "big_talk"),
            (&staging, "thread", "big_talk"),
        ];
        let keys = rows.map(|(row_set, type_name, id)| {
            ConfirmedRow::key(row_set, type_name, &RecordId::named(id))
        });

        let threads = KeySet::typed_rows(&current, "thread");
        let KeySet::KeyRange { table, range } = &threads else {
            panic!("the rows of a type are a range of keys");
        };
        let lower = range.lower(*table);
        let upper = range.upper(*table);

        let held = keys.each_ref().map(|key| threads.holds(key));
        let between = keys.each_ref().map(|key| *lower <= *key.bytes() && *key.bytes() < *upper);

        assert_eq!(held, [false, true, true, false, false, false]);
        assert_eq!(between, held);
    }
}

use std::collections::BTreeMap;

use sync_replica::store::batch::{StoreWrite, StoredRecord};
use sync_replica::store::body::Body;
use sync_replica::store::key::{Key, Range, Table};
use sync_replica::store::selection::{Direction, Selection};
use sync_replica::store::slice::{Answered, Slice};

// The store port in memory, for the proof: bodies under their keys with their search keys, and nothing of what a key means.
#[derive(Default)]
pub struct MemoryStore {
    records: BTreeMap<Key, StoredRecord>,
}

impl MemoryStore {
    pub fn new() -> Self {
        Self::default()
    }

    // A selection's bodies in its order. A range of search keys answers a record once, at the first of its keys met.
    pub fn load(&self, selection: &Selection) -> Answered {
        let mut found: Vec<&Key> = match selection {
            Selection::Keys(keys) => {
                keys.iter().filter(|key| self.records.contains_key(key)).collect()
            }
            Selection::KeyRange { table, range, .. } => {
                let held = self.records.keys();
                held.filter(|key| key.table() == *table && range.holds(key.parts())).collect()
            }
            Selection::SearchRange { table, range, .. } => {
                let held = self.records.iter().filter(|(key, _)| key.table() == *table);
                let mut met: Vec<_> = held
                    .flat_map(|(key, record)| {
                        record.search_keys().iter().map(move |search| (search, key))
                    })
                    .filter(|(search, _)| range.holds(search.parts()))
                    .collect();
                met.sort();
                met.into_iter().map(|(_, key)| key).collect()
            }
        };
        if selection.direction() == Direction::Descending {
            found.reverse();
        }

        let mut once: Vec<&Key> = Vec::new();
        for key in found {
            if !once.contains(&key) {
                once.push(key);
            }
        }
        once.truncate(selection.limit().unwrap_or(usize::MAX));

        let bodies = once.into_iter().filter_map(|key| self.records.get(key));
        Answered::new(
            selection.clone(),
            bodies.map(|record| record.body().clone()).collect(),
        )
    }

    // Everything the store holds, as one transaction that asked each table whole would load it.
    pub fn slice(&self) -> Slice {
        let whole = |table: Table| Selection::key_range(table, Range::new(Vec::new()));
        Slice::new(Table::ALL.into_iter().map(|table| self.load(&whole(table))).collect())
    }

    // The writes of one batch, in their order: a delete takes what its selection finds as the store then stands.
    pub fn apply(&mut self, writes: &[StoreWrite]) {
        for write in writes {
            match write {
                StoreWrite::Put(record) => {
                    self.records.insert(record.body().key().clone(), record.clone());
                }
                StoreWrite::Delete(selection) => {
                    for body in self.load(selection).bodies() {
                        self.records.remove(body.key());
                    }
                }
            }
        }
    }

    pub fn records(&self) -> Vec<&StoredRecord> {
        self.records.values().collect()
    }

    pub fn bodies(&self) -> Vec<Body> {
        self.records.values().map(|record| record.body().clone()).collect()
    }
}

#[cfg(test)]
mod tests {
    use sync_core::id::ReplicaId;
    use sync_core::json::Json;
    use sync_replica::model::device_row::DeviceRow;
    use sync_replica::store::batch::{Batch, Stored};
    use sync_replica::store::key::Handle;

    use super::*;

    #[test]
    fn a_record_put_deleted_with_its_range_and_put_again_is_there() {
        let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
        let first_draft = DeviceRow::new(
            handle.clone(),
            "probe",
            "draft",
            Json::String("First draft".into()),
        );
        let second_draft = DeviceRow::new(
            handle.clone(),
            "probe",
            "draft",
            Json::String("Second draft".into()),
        );
        let stale_note = DeviceRow::new(
            handle.clone(),
            "probe",
            "note",
            Json::String("Stale note".into()),
        );

        let mut store = MemoryStore::new();
        let mut earlier = Batch::new();
        earlier.put(&stale_note);
        store.apply(&earlier.into_writes(&Slice::default()));

        let mut batch = Batch::new();
        batch.put(&first_draft);
        batch.delete(Selection::replica(Table::DeviceRow, &handle));
        batch.put(&second_draft);
        store.apply(&batch.into_writes(&store.slice()));

        assert_eq!(store.records(), [&second_draft.stored()[0]]);
    }
}

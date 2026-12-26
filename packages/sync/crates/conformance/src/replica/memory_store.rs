use std::collections::BTreeMap;

use sync_replica::errors::AnswerError;
use sync_replica::store::batch::StoreWrite;
use sync_replica::store::body::Body;
use sync_replica::store::entity::StoredRecord;
use sync_replica::store::key::{Key, Range, SearchKey, Table};
use sync_replica::store::selection::{Direction, KeySet, Selection};
use sync_replica::store::slice::{Answered, Met};

// The store port in memory, for the proof: bodies under their keys with their search keys, and nothing of what a key means.
#[derive(Clone, Default)]
pub struct MemoryStore {
    records: BTreeMap<Key, StoredRecord>,
}

impl MemoryStore {
    pub fn new() -> Self {
        Self::default()
    }

    // A store as a test finds it: these records and no others, however they came to be there.
    pub fn holding(records: Vec<StoredRecord>) -> Self {
        let records = records.into_iter().map(|record| (record.body().key().clone(), record));
        Self {
            records: records.collect(),
        }
    }

    // Each entry of the index a range of search keys holds as the store stands: a record at each search key it holds there, upwards by search key and under one search key by the record's own key.
    pub fn met(&self, table: Table, range: &Range) -> Vec<(&SearchKey, &StoredRecord)> {
        let held = self.records.values().filter(|record| record.body().key().table() == table);
        let entries = held.flat_map(|record| {
            record.search_keys().iter().map(move |search_key| (search_key, record))
        });

        let mut met: Vec<(&SearchKey, &StoredRecord)> =
            entries.filter(|(search_key, _)| range.holds(search_key.parts())).collect();
        met.sort_by_key(|(search_key, record)| (*search_key, record.body().key()));
        met
    }

    // The key of every record a key set names as the store stands, upwards: under a range of search keys, at each entry of the index.
    pub fn named(&self, key_set: &KeySet) -> Vec<&Key> {
        match key_set {
            KeySet::Keys(keys) => {
                let held = keys.iter().filter_map(|key| self.records.get_key_value(key));
                held.map(|(key, _)| key).collect()
            }
            KeySet::KeyRange { table, range } => {
                let held = self.records.keys();
                held.filter(|key| key.table() == *table && range.holds(key.parts())).collect()
            }
            KeySet::SearchRange { table, range } => {
                let met = self.met(*table, range).into_iter();
                met.map(|(_, record)| record.body().key()).collect()
            }
        }
    }

    // A selection's answer as a store gives it by itself: what the walk met, in its direction and no further than its limit. Under a range of search keys that is each entry of the index, so a record of two search keys there is met twice and a limit counts both.
    pub fn load(&self, selection: &Selection) -> Result<Answered, AnswerError> {
        let limit = selection.limit().unwrap_or(usize::MAX);

        match selection.key_set() {
            KeySet::Keys(_) | KeySet::KeyRange { .. } => {
                let mut named = self.named(selection.key_set());
                if selection.direction() == Direction::Descending {
                    named.reverse();
                }
                named.truncate(limit);

                let bodies = named.into_iter().filter_map(|key| self.records.get(key));
                Answered::new(
                    selection.clone(),
                    bodies.map(|record| record.body().clone()).collect(),
                )
            }
            KeySet::SearchRange { table, range } => {
                let mut met = self.met(*table, range);
                if selection.direction() == Direction::Descending {
                    met.reverse();
                }
                met.truncate(limit);

                let met = met.into_iter().map(|(search_key, record)| {
                    Met::new(search_key.clone(), record.body().clone())
                });
                Answered::met(selection.clone(), met.collect())
            }
        }
    }

    // The writes of one decision, in their order: a delete takes every record its key set names as the store then stands.
    pub fn apply(&mut self, writes: &[StoreWrite]) {
        for write in writes {
            match write {
                StoreWrite::Put(record) => {
                    self.records.insert(record.body().key().clone(), record.clone());
                }
                StoreWrite::Delete(key_set) => {
                    let taken: Vec<Key> = self.named(key_set).into_iter().cloned().collect();
                    for key in &taken {
                        self.records.remove(key);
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
    use sync_replica::store::entity::Stored;
    use sync_replica::store::key::{Handle, Table};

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

        let mut store = MemoryStore::holding(stale_note.stored());
        store.apply(&[
            StoreWrite::Put(first_draft.stored().remove(0)),
            StoreWrite::Delete(KeySet::replica(Table::DeviceRow, &handle)),
            StoreWrite::Put(second_draft.stored().remove(0)),
        ]);

        assert_eq!(store.records(), [&second_draft.stored()[0]]);
    }
}

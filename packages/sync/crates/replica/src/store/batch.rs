use std::collections::{BTreeMap, BTreeSet};

use crate::store::entity::{Stored, StoredRecord};
use crate::store::key::Key;
use crate::store::selection::KeySet;
use crate::store::slice::Slice;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StoreWrite {
    Put(StoredRecord),
    Delete(KeySet),
}

// The writes of one decision in the order they were made, each key put once, where its last put stands. Only a decision holds one.
#[derive(Debug, Default)]
pub(crate) struct Batch {
    writes: Vec<Option<StoreWrite>>,
    puts: BTreeMap<Key, usize>,
    // The keys of what is put again though its body stands: the store finds the record by other search keys, which a slice does not say.
    again: BTreeSet<Key>,
}

impl Batch {
    pub fn new() -> Self {
        Self::default()
    }

    // An earlier put of the same key goes, and this one stands last: a delete of a range between them spares it.
    pub fn put(&mut self, entity: &dyn Stored) {
        for record in entity.stored() {
            let last = self.writes.len();
            if let Some(earlier) = self.puts.insert(record.body().key().clone(), last) {
                self.writes[earlier] = None;
            }

            self.writes.push(Some(StoreWrite::Put(record)));
        }
    }

    // A put of a record under the search keys it has now, whatever body the store holds of it.
    pub fn put_again(&mut self, entity: &dyn Stored) {
        for record in entity.stored() {
            self.again.insert(record.body().key().clone());
        }
        self.put(entity);
    }

    // A delete names its records whole and walks nothing: one that stopped at a limit would take another record once a put before it went.
    pub fn delete(&mut self, key_set: KeySet) {
        self.writes.push(Some(StoreWrite::Delete(key_set)));
    }

    // The writes so far, in the order they were made.
    pub fn writes(&self) -> Vec<&StoreWrite> {
        self.writes.iter().flatten().collect()
    }

    // The writes of a segment after those of the segments before it, as if one decision had made them all.
    pub fn append(&mut self, segment: Self) {
        for write in segment.writes.into_iter().flatten() {
            if let StoreWrite::Put(record) = &write {
                let last = self.writes.len();
                if let Some(earlier) = self.puts.insert(record.body().key().clone(), last) {
                    self.writes[earlier] = None;
                }
            }
            self.writes.push(Some(write));
        }

        self.again.extend(segment.again);
    }

    // What a store that held the slice's bodies has to apply, in order: a put of a body it holds is left out, but for one that is put again. The slice is spent with it.
    pub fn into_writes(self, loaded: Slice) -> Vec<StoreWrite> {
        let mut deletes: Vec<KeySet> = Vec::new();
        let mut writes = Vec::new();

        for write in self.writes.into_iter().flatten() {
            match &write {
                StoreWrite::Put(record) => {
                    // A record a delete before it may have taken is put, whatever the store held under its key.
                    let key = record.body().key();
                    let held = loaded.body(key) == Some(record.body());
                    let taken =
                        deletes.iter().any(|delete| delete.may_find(key, record.search_keys()));
                    if held && !taken && !self.again.contains(key) {
                        continue;
                    }
                }
                StoreWrite::Delete(key_set) => deletes.push(key_set.clone()),
            }

            writes.push(write);
        }

        writes
    }
}

#[cfg(test)]
mod tests {
    use sync_core::declarations::registry::Registry;
    use sync_core::id::ReplicaId;
    use sync_core::json::Json;

    use super::*;
    use crate::model::device_row::DeviceRow;
    use crate::store::key::{Handle, Table};
    use crate::store::selection::Selection;
    use crate::store::slice::Answered;

    fn draft(text: &str) -> DeviceRow {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
        let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());

        DeviceRow::new(
            handle,
            &registry,
            "probe",
            "draft",
            Json::String(text.into()),
        )
    }

    // A slice of one answer: the device rows of the draft's replica, which held this one.
    fn loaded(held: &DeviceRow) -> Slice {
        let every_device_row = Selection::new(KeySet::replica(Table::DeviceRow, held.handle()));
        let bodies = held.stored().into_iter().map(|record| record.body().clone());
        Slice::new(vec![
            Answered::new(every_device_row, bodies.collect()).unwrap(),
        ])
    }

    #[test]
    fn a_record_put_again_after_its_range_was_deleted_is_written_after_the_delete() {
        let first_draft = draft("First draft");
        let second_draft = draft("Second draft");
        let every_device_row = KeySet::replica(Table::DeviceRow, first_draft.handle());

        let mut batch = Batch::new();
        batch.put(&first_draft);
        batch.delete(every_device_row.clone());
        batch.put(&second_draft);

        let written = [
            StoreWrite::Delete(every_device_row),
            StoreWrite::Put(second_draft.stored().remove(0)),
        ];
        assert_eq!(batch.into_writes(Slice::default()), written);
    }

    #[test]
    fn a_record_put_as_the_store_holds_it_is_left_out_and_a_changed_one_is_written() {
        let first_draft = draft("First draft");
        let second_draft = draft("Second draft");

        let mut left_alone = Batch::new();
        left_alone.put(&first_draft);
        let mut changed = Batch::new();
        changed.put(&second_draft);
        let mut never_read = Batch::new();
        never_read.put(&first_draft);

        let put = |draft: &DeviceRow| vec![StoreWrite::Put(draft.stored().remove(0))];
        assert_eq!(left_alone.into_writes(loaded(&first_draft)), []);
        assert_eq!(
            changed.into_writes(loaded(&first_draft)),
            put(&second_draft)
        );
        assert_eq!(never_read.into_writes(Slice::default()), put(&first_draft));
    }

    #[test]
    fn a_record_changed_and_changed_back_in_one_decision_leaves_the_store_as_it_was() {
        let first_draft = draft("First draft");
        let second_draft = draft("Second draft");

        let mut batch = Batch::new();
        batch.put(&second_draft);
        batch.put(&first_draft);

        assert_eq!(batch.into_writes(loaded(&first_draft)), []);
    }

    #[test]
    fn a_record_put_as_the_store_holds_it_is_written_once_a_delete_before_it_may_take_it() {
        let first_draft = draft("First draft");
        let every_device_row = KeySet::replica(Table::DeviceRow, first_draft.handle());
        let every_notice = KeySet::replica(Table::Notice, first_draft.handle());

        let mut taken = Batch::new();
        taken.delete(every_device_row.clone());
        taken.put(&first_draft);
        let mut spared = Batch::new();
        spared.delete(every_notice.clone());
        spared.put(&first_draft);
        let mut deleted_after = Batch::new();
        deleted_after.put(&first_draft);
        deleted_after.delete(every_device_row.clone());

        let put = StoreWrite::Put(first_draft.stored().remove(0));
        assert_eq!(
            taken.into_writes(loaded(&first_draft)),
            [StoreWrite::Delete(every_device_row.clone()), put]
        );
        assert_eq!(
            spared.into_writes(loaded(&first_draft)),
            [StoreWrite::Delete(every_notice)]
        );
        assert_eq!(
            deleted_after.into_writes(loaded(&first_draft)),
            [StoreWrite::Delete(every_device_row)]
        );
    }

    // Two gestures of an act that write one record: the store is told of it once, as the second left it. And what a gesture puts again is put, though the store holds that very body.
    #[test]
    fn a_batch_appended_to_another_writes_as_one_decision_of_both_would() {
        let first_draft = draft("First draft");
        let second_draft = draft("Second draft");

        let mut changed_twice = Batch::new();
        changed_twice.put(&first_draft);
        let mut second_gesture = Batch::new();
        second_gesture.put(&second_draft);
        changed_twice.append(second_gesture);
        let mut found_elsewhere = Batch::new();
        let mut moving_gesture = Batch::new();
        moving_gesture.put_again(&first_draft);
        found_elsewhere.append(moving_gesture);

        let put = |draft: &DeviceRow| [StoreWrite::Put(draft.stored().remove(0))];
        assert_eq!(
            changed_twice.into_writes(Slice::default()),
            put(&second_draft)
        );
        assert_eq!(
            found_elsewhere.into_writes(loaded(&first_draft)),
            put(&first_draft)
        );
    }
}

use sync_conformance::probe::load_probe_registry;
use sync_conformance::replica::memory_store::MemoryStore;
use sync_core::id::{ReplicaId, ScopeRef};
use sync_core::json::Json;
use sync_replica::model::cancellation_receipt::CancellationReceipt;
use sync_replica::model::confirmed_row::ConfirmedRow;
use sync_replica::model::cursor_rec::CursorRec;
use sync_replica::model::device::Device;
use sync_replica::model::device_meta::DeviceMeta;
use sync_replica::model::device_row::DeviceRow;
use sync_replica::model::inverse_request::InverseRequest;
use sync_replica::model::notice::Notice;
use sync_replica::model::outbox_entry::OutboxEntry;
use sync_replica::model::replica_meta::ReplicaMeta;
use sync_replica::model::reversible_act::ReversibleAct;
use sync_replica::model::scope_records::{KnownScope, SpentId};
use sync_replica::model::unread::Unread;
use sync_replica::store::batch::{Batch, StoreWrite, Stored, StoredRecord};
use sync_replica::store::body::Body;
use sync_replica::store::key::{Handle, Table};
use sync_replica::store::selection::{KeySet, Selection};
use sync_replica::store::slice::Slice;

use crate::corpus_devices::CorpusDevices;

#[test]
fn every_body_read_by_its_entity_is_put_again_as_the_same_bytes_under_the_same_search_keys() {
    let mut read = 0;
    let mut kept_unread = 0;
    let mut changed: Vec<String> = Vec::new();

    let corpora = CorpusDevices::all();
    for corpus in &corpora {
        let registry = corpus.registry();

        for device in corpus.devices() {
            let store = device.seeded(registry).unwrap();

            for record in store.records() {
                let body = record.body();
                let again = match body.key().table() {
                    Table::DeviceMeta => DeviceMeta::decode(body).map(|meta| meta.stored()),
                    Table::ReplicaMeta => ReplicaMeta::decode(body).map(|meta| meta.stored()),
                    Table::ConfirmedRow => {
                        ConfirmedRow::decode(body, registry).map(|row| row.stored())
                    }
                    Table::SpentId => SpentId::decode(body).map(|spent| spent.stored()),
                    Table::CursorRec => CursorRec::decode(body).map(|cursor| cursor.stored()),
                    Table::KnownScope => KnownScope::decode(body).map(|known| known.stored()),
                    Table::Notice => Notice::decode(body, registry).map(|notice| notice.stored()),
                    Table::DeviceRow => DeviceRow::decode(body).map(|row| row.stored()),
                    Table::ReversibleAct => ReversibleAct::decode(body).map(|act| act.stored()),
                    Table::InverseRequest => {
                        InverseRequest::decode(body).map(|request| request.stored())
                    }
                    Table::CancellationReceipt => {
                        CancellationReceipt::decode(body).map(|receipt| receipt.stored())
                    }
                    // An entry is read from its two bodies together, after the others.
                    Table::OutboxEntry => continue,
                };

                // A body its type does not read is put again as stored, found by the gesture its key names and by nothing else.
                read += usize::from(again.is_ok());
                kept_unread += usize::from(again.is_err());
                let again: Vec<StoredRecord> =
                    again.unwrap_or_else(|error| Unread::new(body.clone(), error).stored());
                if again != [record.clone()] {
                    changed.push(format!("{} · {:?}", device.place(), body.key()));
                }
            }

            let records = store.records();
            let halves =
                records.iter().filter(|record| record.body().key().table() == Table::OutboxEntry);
            let halves: Vec<StoredRecord> = halves.map(|record| (*record).clone()).collect();
            let same_entry = |one: &StoredRecord, other: &StoredRecord| {
                one.body().key().parts()[..2] == other.body().key().parts()[..2]
            };
            for halves in halves.chunk_by(same_entry) {
                let bodies: Vec<Body> = halves.iter().map(|half| half.body().clone()).collect();
                let again = OutboxEntry::decode(&bodies, registry).map(|entry| entry.stored());

                read += if again.is_ok() { bodies.len() } else { 0 };
                kept_unread += if again.is_err() { bodies.len() } else { 0 };
                let again: Vec<StoredRecord> = again.unwrap_or_else(|error| {
                    let kept = bodies.iter().map(|body| Unread::new(body.clone(), error.clone()));
                    kept.flat_map(|kept| kept.stored()).collect()
                });
                if again != halves {
                    changed.push(format!("{} · {:?}", device.place(), bodies[0].key()));
                }
            }
        }
    }

    assert_eq!(changed, [] as [String; 0]);
    assert_eq!(read, 10524);
    assert_eq!(kept_unread, 13);
}

// A decision that reads a device and puts every entity of it unchanged writes nothing: each body is as the store holds it.
#[test]
fn a_device_read_from_its_store_and_put_again_unchanged_writes_nothing() {
    let mut bodies = 0;
    let mut written: Vec<String> = Vec::new();

    let corpora = CorpusDevices::all();
    for corpus in &corpora {
        for device in corpus.devices() {
            let store = device.seeded(corpus.registry()).unwrap();

            let read = Device::read(&store.bodies(), corpus.registry()).unwrap();
            let mut batch = Batch::new();
            read.seed(&mut batch);

            bodies += store.bodies().len();
            for write in batch.into_writes(store.slice()) {
                written.push(format!("{} · {write:?}", device.place()));
            }
        }
    }

    assert_eq!(written, [] as [String; 0]);
    assert_eq!(bodies, 10537);
}

// An entry's halves change apart: where it stands at each step, what it wrote only when the law rewrites it.
#[test]
fn an_entry_changed_and_put_writes_the_half_that_changed_and_reads_back_as_it_was_put() {
    let registry = load_probe_registry().unwrap();
    let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
    let entry = |standing: &str, writing: &str| {
        let entry = format!(
            r#"{{"localId":"g1/0","gestureId":"g1","scope":"self/probe","lineage":"anon","releaseAt":0,{standing},
                "stamp":"5000:0:r_aaaaaaaaaaaa",{writing}
                "intent":{{"scope":"self/probe","gestureId":"g1",
                           "d":[{{"t":"card","id":"cardAAAA0001","f":{{"title":["Big task","5000:0:r_aaaaaaaaaaaa"]}}}}]}}}}"#
        );
        OutboxEntry::new(
            handle.clone(),
            &registry,
            &Json::parse(entry.as_bytes()).unwrap(),
        )
        .unwrap()
    };
    let ready = entry(r#""state":"ready","commitOrder":1"#, "");
    let sent = entry(r#""state":"sent","commitOrder":1,"n":1"#, "");
    let rebased = entry(
        r#""state":"ready","commitOrder":1"#,
        r#""baseTexts":{"card/cardAAAA0001/body":"First draft"},"#,
    );

    let mut store = MemoryStore::new();
    let mut seed = Batch::new();
    seed.put(&ready);
    store.apply(&seed.into_writes(Slice::default()));

    let writes_of = |store: &MemoryStore, changed: &OutboxEntry| {
        let mut batch = Batch::new();
        batch.put(changed);
        batch.into_writes(store.slice())
    };
    let halves = |writes: &[StoreWrite]| -> Vec<String> {
        let halves = writes.iter().map(|write| match write {
            StoreWrite::Put(record) => record.body().key().text(2, "a half").unwrap().into(),
            StoreWrite::Delete(_) => "a delete".into(),
        });
        halves.collect()
    };
    let read_back = |store: &MemoryStore| {
        let halves = store.load(&Selection::new(KeySet::replica(
            Table::OutboxEntry,
            &handle,
        )));
        OutboxEntry::decode(halves.bodies(), &registry).unwrap()
    };

    let left_alone = writes_of(&store, &ready);
    assert_eq!(halves(&left_alone), [] as [&str; 0]);

    let moved_a_step = writes_of(&store, &sent);
    store.apply(&moved_a_step);
    let by_state = store.load(&Selection::new(KeySet::standing(&handle, "sent")));
    assert_eq!(halves(&moved_a_step), ["standing"]);
    assert_eq!(read_back(&store), sent);
    assert_eq!(by_state.bodies().len(), 1);

    let rewritten_and_requeued = writes_of(&store, &rebased);
    store.apply(&rewritten_and_requeued);
    assert_eq!(halves(&rewritten_and_requeued), ["standing", "writing"]);
    assert_eq!(read_back(&store), rebased);

    let rewritten_alone = writes_of(&store, &ready);
    store.apply(&rewritten_alone);
    assert_eq!(halves(&rewritten_alone), ["writing"]);
    assert_eq!(read_back(&store), ready);
}

// A sign-in moves the signed-out replica's work into the account's: the same writing under another key is another record.
#[test]
fn an_entry_moved_to_another_replica_is_put_whole_while_its_old_replica_goes_by_one_range() {
    let registry = load_probe_registry().unwrap();
    let signed_out = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
    let account = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000002").unwrap());
    let entry = |handle: &Handle, lineage: &str, commit_order: u64| {
        let entry = format!(
            r#"{{"localId":"g1/0","gestureId":"g1","scope":"self/probe","state":"ready","lineage":"{lineage}",
                "commitOrder":{commit_order},"releaseAt":0,"stamp":"5000:0:r_aaaaaaaaaaaa",
                "intent":{{"scope":"self/probe","gestureId":"g1",
                           "d":[{{"t":"card","id":"cardAAAA0001","f":{{"title":["Big task","5000:0:r_aaaaaaaaaaaa"]}}}}]}}}}"#
        );
        OutboxEntry::new(
            handle.clone(),
            &registry,
            &Json::parse(entry.as_bytes()).unwrap(),
        )
        .unwrap()
    };
    let queued_signed_out = entry(&signed_out, "anon", 1);
    let moved = entry(&account, "John Doe", 7);

    let mut store = MemoryStore::new();
    let mut seed = Batch::new();
    seed.put(&queued_signed_out);
    store.apply(&seed.into_writes(Slice::default()));

    let mut batch = Batch::new();
    batch.delete(KeySet::replica(Table::OutboxEntry, &signed_out));
    batch.put(&moved);
    store.apply(&batch.into_writes(store.slice()));

    let left_behind = store.load(&Selection::new(KeySet::replica(
        Table::OutboxEntry,
        &signed_out,
    )));
    let carried = store.load(&Selection::new(KeySet::replica(
        Table::OutboxEntry,
        &account,
    )));
    assert_eq!(left_behind.bodies(), []);
    assert_eq!(
        OutboxEntry::decode(carried.bodies(), &registry).unwrap(),
        moved
    );
}

// What a decision did earlier in its batch decides whether an entry as the store held it must be written after all.
#[test]
fn an_entry_put_as_it_was_read_is_written_only_where_the_batch_changed_or_deleted_it_before() {
    let registry = load_probe_registry().unwrap();
    let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
    let entry = |state: &str| {
        let entry = format!(
            r#"{{"localId":"g1/0","gestureId":"g1","scope":"self/probe","state":"{state}","lineage":"anon",
                "commitOrder":1,"releaseAt":0,"stamp":"5000:0:r_aaaaaaaaaaaa",
                "intent":{{"scope":"self/probe","gestureId":"g1","cmd":{{"name":"probe.capture","args":{{}}}}}}}}"#
        );
        OutboxEntry::new(
            handle.clone(),
            &registry,
            &Json::parse(entry.as_bytes()).unwrap(),
        )
        .unwrap()
    };
    let ready = entry("ready");
    let sent = entry("sent");
    let whole_queue = KeySet::replica(Table::OutboxEntry, &handle);

    let mut store = MemoryStore::new();
    let mut seed = Batch::new();
    seed.put(&ready);
    store.apply(&seed.into_writes(Slice::default()));
    let read_back = |store: &MemoryStore| {
        let halves = store.load(&Selection::new(whole_queue.clone()));
        OutboxEntry::decode(halves.bodies(), &registry).unwrap()
    };

    let mut changed_and_back = Batch::new();
    changed_and_back.put(&sent);
    changed_and_back.put(&ready);
    let writes = changed_and_back.into_writes(store.slice());
    assert_eq!(writes, []);
    store.apply(&writes);
    assert_eq!(read_back(&store), ready);

    let mut deleted_then_put = Batch::new();
    deleted_then_put.delete(whole_queue.clone());
    deleted_then_put.put(&ready);
    let writes = deleted_then_put.into_writes(store.slice());
    assert_eq!(writes.len(), 3);
    store.apply(&writes);
    assert_eq!(read_back(&store), ready);

    let mut found_by_its_scope_then_put = Batch::new();
    let scope = ScopeRef::new("self/probe").unwrap();
    found_by_its_scope_then_put.delete(KeySet::touching_scope(&handle, &scope));
    found_by_its_scope_then_put.put(&ready);
    let writes = found_by_its_scope_then_put.into_writes(store.slice());
    assert_eq!(writes.len(), 2);
    store.apply(&writes);
    assert_eq!(read_back(&store), ready);
}

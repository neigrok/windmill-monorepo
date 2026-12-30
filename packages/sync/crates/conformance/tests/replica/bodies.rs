use sync_conformance::replica::memory_host::MemoryHost;
use sync_replica::model::cancellation_receipt::CancellationReceipt;
use sync_replica::model::confirmed_row::ConfirmedRow;
use sync_replica::model::cursor_rec::CursorRec;
use sync_replica::model::device_meta::DeviceMeta;
use sync_replica::model::device_row::DeviceRow;
use sync_replica::model::inverse_request::InverseRequest;
use sync_replica::model::notice::Notice;
use sync_replica::model::outbox_entry::OutboxEntry;
use sync_replica::model::replica_meta::ReplicaMeta;
use sync_replica::model::reversible_act::ReversibleAct;
use sync_replica::model::scope_records::{KnownScope, SpentId};
use sync_replica::model::unread::Unread;
use sync_replica::store::body::Body;
use sync_replica::store::entity::{Entity, Stored, StoredRecord};
use sync_replica::store::key::Table;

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
            let host = device.seeded(corpus.replica());
            let store = host.store();

            for record in store.records() {
                let body = record.body();
                let alone = &[];
                let again = match body.key().table() {
                    Table::DeviceMeta => {
                        DeviceMeta::read(body, alone, registry).map(|meta| meta.stored())
                    }
                    Table::ReplicaMeta => {
                        ReplicaMeta::read(body, alone, registry).map(|meta| meta.stored())
                    }
                    Table::ConfirmedRow => {
                        ConfirmedRow::read(body, alone, registry).map(|row| row.stored())
                    }
                    Table::SpentId => {
                        SpentId::read(body, alone, registry).map(|spent| spent.stored())
                    }
                    Table::CursorRec => {
                        CursorRec::read(body, alone, registry).map(|cursor| cursor.stored())
                    }
                    Table::KnownScope => {
                        KnownScope::read(body, alone, registry).map(|known| known.stored())
                    }
                    Table::Notice => {
                        Notice::read(body, alone, registry).map(|notice| notice.stored())
                    }
                    Table::DeviceRow => {
                        DeviceRow::read(body, alone, registry).map(|row| row.stored())
                    }
                    Table::ReversibleAct => {
                        ReversibleAct::read(body, alone, registry).map(|act| act.stored())
                    }
                    Table::InverseRequest => {
                        InverseRequest::read(body, alone, registry).map(|request| request.stored())
                    }
                    Table::CancellationReceipt => CancellationReceipt::read(body, alone, registry)
                        .map(|receipt| receipt.stored()),
                    // An entry is read from its two bodies together, after the others.
                    Table::OutboxEntry => continue,
                };

                // A body its type does not read is put again as stored, found by the gesture its key names and by nothing else.
                read += usize::from(again.is_ok());
                kept_unread += usize::from(again.is_err());
                let again: Vec<StoredRecord> = again.unwrap_or_else(|error| {
                    Unread::new(body.key().clone(), body.canonical().unwrap(), error).stored()
                });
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
                let again = OutboxEntry::read(&bodies[0], &bodies[1..], registry)
                    .map(|entry| entry.stored());

                read += if again.is_ok() { bodies.len() } else { 0 };
                kept_unread += if again.is_err() { bodies.len() } else { 0 };
                let again: Vec<StoredRecord> = again.unwrap_or_else(|error| {
                    let kept = bodies.iter().map(|body| {
                        Unread::new(body.key().clone(), body.canonical().unwrap(), error.clone())
                    });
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

// A device is read from bodies alone, so one read from a store and seeded into another leaves that store record for record.
#[test]
fn a_device_read_from_its_store_and_seeded_into_another_leaves_the_same_records() {
    let mut records = 0;
    let mut changed: Vec<&str> = Vec::new();

    let corpora = CorpusDevices::all();
    for corpus in &corpora {
        for device in corpus.devices() {
            let host = device.seeded(corpus.replica());
            let read = host.device().unwrap();

            let mut seeded_again = MemoryHost::new(corpus.replica());
            seeded_again.seed(read).unwrap();

            records += host.store().records().len();
            if seeded_again.store().records() != host.store().records() {
                changed.push(device.place());
            }
        }
    }

    assert_eq!(changed, [] as [&str; 0]);
    assert_eq!(records, 10537);
}

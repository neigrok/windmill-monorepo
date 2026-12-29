use std::collections::{BTreeMap, BTreeSet};

use sync_conformance::replica::byte_store::{ByteMet, ByteSelection, ByteSet};
use sync_conformance::replica::client_steps::{StepCall, StepHost};
use sync_conformance::replica::door_host::DoorHost;
use sync_replica::store::body::Body;
use sync_replica::store::key::{Key, KeyPart, Range, SearchKey, Table};
use sync_replica::store::selection::{Direction, KeySet, Selection};
use sync_replica::store::slice::{Answered, Met};

use crate::corpus_devices::CorpusDevices;

// A key is its bytes: what the keys of the corpora's devices order and find as parts, their bytes order and find alike.

#[test]
fn over_every_corpus_device_the_order_of_keys_and_of_search_keys_is_the_order_of_their_bytes() {
    let mut keys: BTreeSet<Key> = BTreeSet::new();
    let mut search_keys: BTreeSet<(Table, SearchKey)> = BTreeSet::new();

    let corpora = CorpusDevices::all();
    for corpus in &corpora {
        for device in corpus.devices() {
            let host = device.seeded(corpus.replica());
            for record in host.store().records() {
                let key = record.body().key();
                keys.insert(key.clone());

                let found_by = record.search_keys().iter().cloned();
                search_keys.extend(found_by.map(|search_key| (key.table(), search_key)));
            }
        }
    }

    // The keys stand in the order of their bytes and the search keys in that of their parts, and in each set the other order rises from each to the next too.
    let key_parts = keys.iter().map(|key| (key.table(), key.parts()));
    assert!(key_parts.is_sorted_by(|one, next| one < next));
    let key_bytes: Vec<&[u8]> = keys.iter().map(Key::bytes).collect();
    assert!(key_bytes.is_sorted_by(|one, next| one < next));
    let search_bytes: Vec<Vec<u8>> =
        search_keys.iter().map(|(table, search_key)| search_key.bytes(*table)).collect();
    assert!(search_bytes.is_sorted_by(|one, next| one < next));

    // A key begins another where its bytes begin the other's and a part follows them, which is what a range's two bounds rest on.
    let mut begun_otherwise = 0;
    for (key, bytes) in keys.iter().zip(&key_bytes) {
        for (other, other_bytes) in keys.iter().zip(&key_bytes) {
            let begins = key.table() == other.table() && other.parts().starts_with(key.parts());
            let followed = other_bytes.strip_prefix(*bytes);
            let begun = followed.is_some_and(|rest| rest.first() != Some(&KeyPart::PAST));
            begun_otherwise += usize::from(begins != begun);
        }
    }
    assert_eq!(begun_otherwise, 0);

    let read_back =
        keys.iter().zip(&key_bytes).filter(|(key, bytes)| Key::read(bytes).as_ref() == Ok(*key));
    assert_eq!(read_back.count(), keys.len());
    // Of the search keys 18 are positions: a notice is found by its replica and its place among that replica's, and the corpora's devices hold 18 such places. Ten are kinds: a device row is found by its replica, its product and the kind its key is of.
    assert_eq!((keys.len(), search_keys.len()), (407, 435));
}

// The same store twice: through the calls it holds keys as parts, and through the door as bytes it never reads.
#[test]
fn over_every_corpus_device_a_ranges_two_bounds_find_in_a_store_of_bytes_what_its_parts_find() {
    let mut ranges_asked = 0;
    let mut found = 0;
    let mut met_again = 0;

    let corpora = CorpusDevices::all();
    for corpus in &corpora {
        for device in corpus.devices() {
            let by_parts = device.seeded(corpus.replica());
            let mut by_bytes = DoorHost::new(corpus.door());
            by_bytes.request(&StepCall::seed_device(device.device())).unwrap();

            // Every range a key or a search key of the device lies in: each run of parts it begins with, alone, past its next part and up to it.
            let ranges = |parts: &[KeyPart]| {
                let mut ranges = Vec::new();
                for begun in 0..=parts.len() {
                    let whole = Range::new(parts[..begun].to_vec());
                    ranges.push(whole.clone());

                    if let Some(next) = parts.get(begun) {
                        ranges.push(whole.clone().with_after(vec![next.clone()]));
                        ranges.push(whole.with_through(vec![next.clone()]));
                    }
                }
                ranges
            };
            let mut asked: BTreeMap<ByteSet, KeySet> = BTreeMap::new();
            for record in by_parts.store().records() {
                let table = record.body().key().table();

                for range in ranges(record.body().key().parts()) {
                    let bounds = ByteSet::KeyRange {
                        table: table.name().into(),
                        lower: range.lower(table),
                        upper: range.upper(table),
                    };
                    asked.entry(bounds).or_insert(KeySet::KeyRange { table, range });
                }

                for search_key in record.search_keys() {
                    for range in ranges(search_key.parts()) {
                        let bounds = ByteSet::SearchRange {
                            table: table.name().into(),
                            lower: range.lower(table),
                            upper: range.upper(table),
                        };
                        asked.entry(bounds).or_insert(KeySet::SearchRange { table, range });
                    }
                }
            }

            for (byte_set, key_set) in asked {
                ranges_asked += 1;

                // Whole and upwards, the first record upwards, and the first two downwards: where a walk ends is the order's to say.
                let walks = [
                    (Selection::new(key_set.clone()), false, None),
                    (
                        Selection::first(key_set.clone(), 1, Direction::Ascending),
                        false,
                        Some(1),
                    ),
                    (
                        Selection::first(key_set.clone(), 2, Direction::Descending),
                        true,
                        Some(2),
                    ),
                ];
                for (selection, descending, limit) in walks {
                    let parts_found = by_parts.store().load(&selection).unwrap();

                    // What the store of bytes met is read as the door reads it: each key from its bytes, and under a range of search keys the search key a record was met at, which makes it an answer or none.
                    let walked = ByteSelection::new(byte_set.clone(), descending, limit);
                    let bytes_met = by_bytes.store().load(&walked);
                    let body = |met: &ByteMet<'_>| {
                        let key = Key::read(met.record().key()).unwrap();
                        Body::stored(key, met.record().body())
                    };
                    let bytes_found = match &key_set {
                        KeySet::Keys(_) | KeySet::KeyRange { .. } => {
                            Answered::new(selection, bytes_met.iter().map(body).collect())
                        }
                        KeySet::SearchRange { table, .. } => {
                            let met = bytes_met.iter().map(|met| {
                                let search_key = met.search_key().unwrap();
                                let search_key = SearchKey::read(*table, search_key).unwrap();
                                Met::new(search_key, body(met))
                            });
                            Answered::met(selection, met.collect())
                        }
                    };

                    assert_eq!(
                        bytes_found.as_ref(),
                        Ok(&parts_found),
                        "{} · {key_set:?}",
                        device.place()
                    );

                    // A record of several search keys in one range is met at each of them, and a limit counts each.
                    let met: Vec<&Key> = parts_found.bodies().iter().map(Body::key).collect();
                    let records: BTreeSet<&Key> = met.iter().copied().collect();
                    found += met.len();
                    met_again += met.len() - records.len();
                }
            }
        }
    }

    // A notice's position is a search key beside the gesture id it carries: its ranges are asked with the others, and a range that holds both keys of a notice meets it at each. A device row's kind is its one search key, so its ranges meet no record twice.
    assert_eq!((ranges_asked, found, met_again), (104859, 358457, 18275));
}

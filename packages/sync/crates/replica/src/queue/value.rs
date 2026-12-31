use std::collections::BTreeSet;
use std::slice;

use sync_core::declarations::registry::Registry;
use sync_core::id::ScopeRef;

use crate::errors::{BodyError, KeyError};
use crate::model::outbox_entry::OutboxEntry;
use crate::queue::ending::Ending;
use crate::store::body::Body;
use crate::store::entity::Entity;
use crate::store::key::{Handle, Key, SearchKey};
use crate::store::selection::{KeySet, Selection};
use crate::store::slice::{Found, SliceReader};

// The entries of the queue one decision or one reading loaded, in the order they were committed, as a value. A view folds from it and not from the slice, so what a later operation makes of a queue is drawn by the same fold.
#[derive(Clone, Debug, PartialEq)]
pub struct Queue {
    entries: Vec<OutboxEntry>,
}

impl Queue {
    pub fn new(mut entries: Vec<OutboxEntry>) -> Self {
        entries.sort_by_key(OutboxEntry::commit_order);
        Self { entries }
    }

    pub fn entries(&self) -> &[OutboxEntry] {
        &self.entries
    }

    // The entries that key sets of the queue's table name, each whole and once, as an ending leaves them: without those it ends, and each it folds as the fold left it. None where the slice lacks a body. Two levels: the bodies the key sets meet, then the other half of each entry met by one of its two.
    pub(crate) fn read(
        reader: &mut SliceReader<'_>,
        registry: &Registry,
        named: &[KeySet],
        ending: &Ending,
    ) -> Result<Option<Self>, BodyError> {
        let named: Vec<Selection> = named.iter().cloned().map(Selection::new).collect();
        Self::select(reader, registry, &named, ending)
    }

    // Each scope a replica's queue writes, once, off the search keys of the queue's index: however long the queue is, no entry of it is decoded, though a store hands the bodies over with the keys. None where the walk is still to be loaded.
    pub(crate) fn read_written(
        reader: &mut SliceReader<'_>,
        handle: &Handle,
    ) -> Result<Option<Vec<ScopeRef>>, BodyError> {
        let written = Selection::new(KeySet::writing(handle));
        let Some(met_at) = reader.met_at(&written) else {
            return Ok(None);
        };

        // The walk meets a scope at one search key for all the entries that write it, one after another.
        let mut met_at: Vec<&SearchKey> = met_at.iter().collect();
        met_at.dedup();
        let scopes = met_at.into_iter().map(OutboxEntry::met_writing);
        scopes.collect::<Result<Vec<ScopeRef>, BodyError>>().map(Some)
    }

    // The same entries by selections of the queue's table, some of which may stop at a limit.
    pub(crate) fn select(
        reader: &mut SliceReader<'_>,
        registry: &Registry,
        named: &[Selection],
        ending: &Ending,
    ) -> Result<Option<Self>, BodyError> {
        let Some(met) = reader.select_all(named) else {
            return Ok(None);
        };

        // An entry is two bodies under one handle and local id, and several key sets may meet one entry. Both halves of every entry are asked before any is read, so one load brings all that the key sets did not meet.
        let met: BTreeSet<&Key> = met.into_iter().flatten().map(Body::key).collect();
        let pairs = met.into_iter().map(OutboxEntry::pair);
        let pairs = pairs.collect::<Result<BTreeSet<[Key; 2]>, KeyError>>()?;
        let halves: Vec<[Found<'_>; 2]> =
            pairs.iter().map(|pair| pair.each_ref().map(|half| reader.find(half))).collect();

        let mut entries = Vec::new();
        for [standing, writing] in halves {
            let entry = match (standing, writing) {
                (Found::Body(standing), Found::Body(writing)) => {
                    OutboxEntry::read(standing, slice::from_ref(writing), registry)?
                }
                // An entry whose other half the store does not hold is half an entry, which its reading says.
                (Found::Body(half), Found::Absent) | (Found::Absent, Found::Body(half)) => {
                    OutboxEntry::read(half, &[], registry)?
                }
                (Found::Lacking, Found::Body(_) | Found::Absent | Found::Lacking)
                | (Found::Body(_) | Found::Absent, Found::Lacking) => return Ok(None),
                // A pair is answered only for a key that is one of its two, so the body met under that key is found by it.
                (Found::Absent, Found::Absent) => {
                    unreachable!("a body the slice met stands under its own key")
                }
            };
            entries.extend(ending.left(entry));
        }

        Ok(Some(Self::new(entries)))
    }
}

#[cfg(test)]
mod tests {
    use sync_core::id::{RecordId, ReplicaId, ScopeRef};
    use sync_core::json::Json;

    use super::*;
    use crate::errors::KeyError;
    use crate::store::body::Body;
    use crate::store::entity::{Stored, StoredRecord};
    use crate::store::key::{Handle, KeyPart, Table};
    use crate::store::slice::{Answered, Met, Slice};

    #[test]
    fn entries_met_by_several_ranges_are_read_whole_each_once_in_the_order_they_were_committed() {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
        let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
        let scope = ScopeRef::new("self/probe").unwrap();

        // The entry committed first stands second by its key, and writes both cards; the other writes the big task alone.
        let entry = |local: &str, order: u64, cards: &[&str]| {
            let written = cards.iter().map(|card| {
                format!(r#"{{"t":"card","id":"{card}","f":{{"title":["Big task","5000:0:r_aaaaaaaaaaaa"]}}}}"#)
            });
            let entry = format!(
                r#"{{"localId":"{local}/0","gestureId":"{local}","lineage":"A","scope":"self/probe","state":"ready",
                    "commitOrder":{order},"releaseAt":0,"stamp":"5000:0:r_aaaaaaaaaaaa",
                    "intent":{{"scope":"self/probe","gestureId":"{local}","d":[{}]}}}}"#,
                written.collect::<Vec<String>>().join(",")
            );
            OutboxEntry::new(
                handle.clone(),
                &registry,
                &Json::parse(entry.as_bytes()).unwrap(),
            )
            .unwrap()
        };
        let committed_first = entry("g2", 1, &["cardAAAA0001", "cardAAAA0002"]);
        let committed_second = entry("g1", 2, &["cardAAAA0001"]);

        // A store of the two entries, which answers a range of search keys by what it meets and keys by their bodies.
        let stored: Vec<StoredRecord> =
            [&committed_second, &committed_first].iter().flat_map(|entry| entry.stored()).collect();
        let load = |selection: &Selection| match selection.key_set() {
            KeySet::SearchRange { .. } => {
                let mut met = Vec::new();
                for record in &stored {
                    let key = record.body().key();
                    let found_at = record.search_keys().iter();
                    let within = found_at.filter(|at| selection.key_set().meets(at, key));
                    met.extend(within.map(|at| Met::new(at.clone(), record.body().clone())));
                }
                met.sort_by(|a, b| a.at().cmp(&b.at()));
                Answered::met(selection.clone(), met).unwrap()
            }
            KeySet::Keys(keys) => {
                let bodies = stored.iter().map(StoredRecord::body);
                let named = bodies.filter(|body| keys.contains(body.key())).cloned();
                Answered::new(selection.clone(), named.collect()).unwrap()
            }
            KeySet::KeyRange { .. } => {
                unreachable!("the queue is asked by search keys and by keys")
            }
        };
        let touching = |card: &str| {
            let id = RecordId::new(&Json::String(card.into())).unwrap();
            KeySet::touching_in(&handle, "card", &id, &scope)
        };
        let named = [touching("cardAAAA0001"), touching("cardAAAA0002")];

        let nothing_loaded = Slice::default();
        let mut reader = SliceReader::new(&nothing_loaded);
        assert_eq!(
            Queue::read(&mut reader, &registry, &named, &Ending::none()),
            Ok(None)
        );
        let ranges = reader.into_lacks();
        assert_eq!(ranges, named.clone().map(Selection::new));

        // The ranges meet the writings alone, the first entry's twice: the other half of each is asked by its key, both in one selection.
        let writings = Slice::new(ranges.iter().map(load).collect());
        let mut reader = SliceReader::new(&writings);
        assert_eq!(
            Queue::read(&mut reader, &registry, &named, &Ending::none()),
            Ok(None)
        );
        let other_halves = reader.into_lacks();
        let standings = [&committed_second, &committed_first].map(|entry| {
            let [standing, _] = OutboxEntry::keys(entry.handle(), entry.local_id());
            standing
        });
        assert_eq!(
            other_halves,
            [Selection::new(KeySet::keys(standings.into()))]
        );

        let both_halves = writings.with(other_halves.iter().map(load).collect());
        let mut reader = SliceReader::new(&both_halves);
        let queue = Queue::read(&mut reader, &registry, &named, &Ending::none()).unwrap().unwrap();

        assert_eq!(queue.entries(), [committed_first, committed_second]);
        assert_eq!(reader.into_lacks(), []);
    }

    // A store never held such a body by this library's hand. Alone, the two keys of its pair hold nothing; beside a sound entry they hold that entry, which would be read as if the body were not there.
    #[test]
    fn a_body_under_a_key_that_is_neither_half_of_an_entry_is_corrupt_alone_and_beside_a_sound_entry()
     {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
        let replica = "rp_00000000000000000000000000000001";
        let handle = Handle::new(&ReplicaId::new(replica).unwrap());

        let entry = r#"{"localId":"g1/0","gestureId":"g1","lineage":"A","scope":"self/probe","state":"ready",
            "commitOrder":1,"releaseAt":0,"stamp":"5000:0:r_aaaaaaaaaaaa",
            "intent":{"scope":"self/probe","gestureId":"g1","d":[{"t":"card","id":"cardAAAA0001"}]}}"#;
        let sound = OutboxEntry::new(
            handle.clone(),
            &registry,
            &Json::parse(entry.as_bytes()).unwrap(),
        );
        let sound: Vec<Body> =
            sound.unwrap().stored().iter().map(|half| half.body().clone()).collect();

        // The whole queue of the replica, as the store walks it: every body under the handle, in the order of the keys.
        let whole_queue = [KeySet::replica(Table::OutboxEntry, &handle)];
        let read = |stray: &[&str], beside: &[Body]| {
            let parts = [&[replica][..], stray].concat();
            let parts: Vec<KeyPart<'_>> = parts.into_iter().map(KeyPart::text).collect();
            let stray = Body::new(
                Key::new(Table::OutboxEntry, &parts),
                sound[1].canonical().unwrap(),
            );
            let mut bodies: Vec<Body> = beside.iter().cloned().chain([stray]).collect();
            bodies.sort_by(|one, other| one.key().cmp(other.key()));

            let answered = Answered::new(Selection::new(whole_queue[0].clone()), bodies).unwrap();
            let loaded = Slice::new(vec![answered]);
            Queue::read(
                &mut SliceReader::new(&loaded),
                &registry,
                &whole_queue,
                &Ending::none(),
            )
        };
        let no_half = KeyError::new(
            Table::OutboxEntry,
            2,
            "standing or writing, with no part after it",
        );

        // Under the name of no half, without the name of a half, and with a part after it.
        for stray in [
            &["g2/0", "third"][..],
            &["g2/0"],
            &["g2/0", "writing", "more"],
        ] {
            assert_eq!(read(stray, &[]), Err(BodyError::from(no_half.clone())));
        }
        for stray in [
            &["g1/0", "third"][..],
            &["g1/0"],
            &["g1/0", "writing", "more"],
        ] {
            assert_eq!(read(stray, &sound), Err(BodyError::from(no_half.clone())));
        }
    }
}

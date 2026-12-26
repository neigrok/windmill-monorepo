use std::collections::BTreeSet;
use std::slice;

use sync_core::declarations::registry::Registry;

use crate::errors::BodyError;
use crate::model::outbox_entry::OutboxEntry;
use crate::store::entity::Entity;
use crate::store::key::Key;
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

    // The entries that key sets of the queue's table name, each whole and once; none where the slice lacks a body. Two levels: the bodies the key sets meet, then the other half of each entry met by one of its two.
    pub(crate) fn read(
        reader: &mut SliceReader<'_>,
        registry: &Registry,
        named: &[KeySet],
    ) -> Result<Option<Self>, BodyError> {
        let named: Vec<Selection> = named.iter().cloned().map(Selection::new).collect();
        let Some(met) = reader.select_all(&named) else {
            return Ok(None);
        };

        // An entry is two bodies under one handle and local id, and several key sets may meet one entry. Both halves of every entry are asked before any is read, so one load brings all that the key sets did not meet.
        let mut pairs: BTreeSet<[Key; 2]> = BTreeSet::new();
        for body in met.into_iter().flatten() {
            pairs.insert(OutboxEntry::pair(body.key())?);
        }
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
                (Found::Absent, Found::Absent) => {
                    unreachable!("a body the slice met stands under its own key")
                }
            };
            entries.push(entry);
        }

        Ok(Some(Self::new(entries)))
    }
}

#[cfg(test)]
mod tests {
    use sync_core::id::{RecordId, ReplicaId, ScopeRef};
    use sync_core::json::Json;

    use super::*;
    use crate::store::entity::{Stored, StoredRecord};
    use crate::store::key::Handle;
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
        assert_eq!(Queue::read(&mut reader, &registry, &named), Ok(None));
        let ranges = reader.into_lacks();
        assert_eq!(ranges, named.clone().map(Selection::new));

        // The ranges meet the writings alone, the first entry's twice: the other half of each is asked by its key, both in one selection.
        let writings = Slice::new(ranges.iter().map(load).collect());
        let mut reader = SliceReader::new(&writings);
        assert_eq!(Queue::read(&mut reader, &registry, &named), Ok(None));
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
        let queue = Queue::read(&mut reader, &registry, &named).unwrap().unwrap();

        assert_eq!(queue.entries(), [committed_first, committed_second]);
        assert_eq!(reader.into_lacks(), []);
    }
}

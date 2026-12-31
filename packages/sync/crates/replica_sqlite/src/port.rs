use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{OptionalExtension, Transaction, params};
use sync_replica::store::batch::StoreWrite;
use sync_replica::store::body::Body;
use sync_replica::store::entity::StoredRecord;
use sync_replica::store::key::{Key, SearchKey};
use sync_replica::store::selection::{Direction, KeySet, Selection};
use sync_replica::store::slice::{Answered, Met};

use crate::connections::Writer;
use crate::errors::FileFault;

// How many turns have written to a file, by the file's own count: it is read in the state a transaction sees and rises in the transaction that writes. So two readings of one count saw one state, whichever connection or process wrote it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct FileTurn(u64);

impl FileTurn {
    // Where the count stands among the bodies: no table is numbered 0, so no key and no range of keys finds it.
    const PLACE: [u8; 1] = [0];

    pub fn next(self) -> Self {
        Self(self.0 + 1)
    }
}

// What a selection meets in a file, in its walk's order: each body by its number there and its key, and where the walk goes over search keys the one it is met at.
struct Walk {
    met: Vec<(i64, Key)>,
    met_at: Vec<SearchKey>,
}

impl Walk {
    // The selection's answer, from the bodies that were read for every walk, each under its number.
    fn answer(
        self,
        selection: &Selection,
        read: &BTreeMap<i64, Body>,
    ) -> Result<Answered, FileFault> {
        let bodies = self.met.iter().map(|(id, _)| match read.get(id) {
            Some(body) => body.clone(),
            None => unreachable!("every body a walk met is read"),
        });

        let answered = match selection.key_set() {
            KeySet::Keys(_) | KeySet::KeyRange { .. } => {
                Answered::new(selection.clone(), bodies.collect())
            }
            KeySet::SearchRange { .. } => {
                let met = self.met_at.into_iter().zip(bodies);
                let met = met.map(|(search_key, body)| Met::new(search_key, body));
                Answered::met(selection.clone(), met.collect())
            }
        };
        answered.map_err(FileFault::Answer)
    }
}

// The store port over one transaction of a file: bodies by the bytes of their keys, each with its search keys beside it, and nothing of what a key means.
pub struct StorePort<'t> {
    transaction: Transaction<'t>,
}

impl<'t> StorePort<'t> {
    pub fn new(transaction: Transaction<'t>) -> Self {
        Self { transaction }
    }

    // Every selection one evaluation lacked, each with what it finds. Each body is read once for all the walks that meet it, and they share it: a gesture that creates a thousand steps is met at each, by one range of their type or by a range for each name.
    pub fn load_all(&self, selections: &[Selection]) -> Result<Vec<Answered>, FileFault> {
        let walks = selections.iter().map(|selection| self.walk(selection));
        let walks = walks.collect::<Result<Vec<Walk>, FileFault>>()?;

        let bodies = self.bodies(&walks)?;

        let answers = selections.iter().zip(walks);
        answers.map(|(selection, walk)| walk.answer(selection, &bodies)).collect()
    }

    // The bodies a selection meets: a range's in its walk's order and no further than its limit, and those of keys named whole. It reads no value: one past the limit may be of many pages.
    fn walk(&self, selection: &Selection) -> Result<Walk, FileFault> {
        let way = match selection.direction() {
            Direction::Ascending => "ASC",
            Direction::Descending => "DESC",
        };
        // SQLite reads a negative limit as none, which one past its greatest number is too.
        let limit = selection.limit().and_then(|limit| i64::try_from(limit).ok()).unwrap_or(-1);

        let mut met = Vec::new();
        let mut met_at = Vec::new();
        match selection.key_set() {
            KeySet::Keys(keys) => {
                let found = "SELECT id FROM body WHERE place = ?1";
                let mut found = self.transaction.prepare_cached(found).map_err(FileFault::new)?;
                for key in keys {
                    let id = found.query_row([key.bytes()], |row| row.get(0)).optional();
                    let id: Option<i64> = id.map_err(FileFault::new)?;
                    met.extend(id.map(|id| (id, key.clone())));
                }
            }
            KeySet::KeyRange { table, range } => {
                let walk = format!(
                    "SELECT id, place FROM body WHERE place >= ?1 AND place < ?2 \
                     ORDER BY place {way} LIMIT ?3"
                );
                let mut walk = self.transaction.prepare_cached(&walk).map_err(FileFault::new)?;
                let bounds = params![range.lower(*table), range.upper(*table), limit];
                let mut rows = walk.query(bounds).map_err(FileFault::new)?;
                while let Some(row) = rows.next().map_err(FileFault::new)? {
                    let id = row.get(0).map_err(FileFault::new)?;
                    let place: Vec<u8> = row.get(1).map_err(FileFault::new)?;
                    met.push((id, Key::read(&place).map_err(FileFault::Key)?));
                }
            }
            KeySet::SearchRange { table, range } => {
                let walk = format!(
                    "SELECT body.id, body.place, search.place \
                     FROM search JOIN body ON body.id = search.body \
                     WHERE search.place >= ?1 AND search.place < ?2 \
                     ORDER BY search.place {way}, body.place {way} LIMIT ?3"
                );
                let mut walk = self.transaction.prepare_cached(&walk).map_err(FileFault::new)?;
                let bounds = params![range.lower(*table), range.upper(*table), limit];
                let mut rows = walk.query(bounds).map_err(FileFault::new)?;
                while let Some(row) = rows.next().map_err(FileFault::new)? {
                    let id = row.get(0).map_err(FileFault::new)?;
                    let place: Vec<u8> = row.get(1).map_err(FileFault::new)?;
                    let found_at: Vec<u8> = row.get(2).map_err(FileFault::new)?;
                    met.push((id, Key::read(&place).map_err(FileFault::Key)?));
                    met_at.push(SearchKey::read(*table, &found_at).map_err(FileFault::Key)?);
                }
            }
        }

        Ok(Walk { met, met_at })
    }

    // Every body some walks met, once, in the order of their numbers: so the file holds them, and no page is read again for each body on it, whatever order the walks went in.
    fn bodies(&self, walks: &[Walk]) -> Result<BTreeMap<i64, Body>, FileFault> {
        let met = walks.iter().flat_map(|walk| &walk.met);
        let met: BTreeMap<i64, &Key> = met.map(|(id, key)| (*id, key)).collect();

        let found = "SELECT value FROM body WHERE id = ?1";
        let mut found = self.transaction.prepare_cached(found).map_err(FileFault::new)?;
        let mut bodies = BTreeMap::new();
        for (id, key) in met {
            let value: Vec<u8> = found.query_row([id], |row| row.get(0)).map_err(FileFault::new)?;
            bodies.insert(id, Body::stored(key.clone(), &value));
        }

        Ok(bodies)
    }

    // The last turn that wrote what this transaction sees; none did in a file that holds no count yet.
    pub fn file_turn(&self) -> Result<FileTurn, FileFault> {
        let count = "SELECT value FROM body WHERE place = ?1";
        let mut count = self.transaction.prepare_cached(count).map_err(FileFault::new)?;
        let count = count.query_row([FileTurn::PLACE], |row| row.get(0)).optional();
        let count: Option<[u8; 8]> = count.map_err(FileFault::new)?;

        Ok(FileTurn(count.map_or(0, u64::from_be_bytes)))
    }

    // The writes of one decision, in their order: a delete takes every record its key set names as the file then stands. Where there are any the file counts one turn more.
    pub fn apply(&self, writes: &[StoreWrite]) -> Result<(), FileFault> {
        if writes.is_empty() {
            return Ok(());
        }
        let turn = self.file_turn()?.next();
        let count = "INSERT INTO body (place, value) VALUES (?1, ?2) \
                     ON CONFLICT (place) DO UPDATE SET value = excluded.value";
        let mut count = self.transaction.prepare_cached(count).map_err(FileFault::new)?;
        let counted = count.execute(params![FileTurn::PLACE, turn.0.to_be_bytes()]);
        counted.map_err(FileFault::new)?;

        for write in writes {
            match write {
                StoreWrite::Put(record) => self.put(record)?,
                StoreWrite::Delete(key_set) => self.delete(key_set)?,
            }
        }

        Ok(())
    }

    pub fn commit(self) -> Result<(), FileFault> {
        Writer::commit(self.transaction)
    }

    // A body under its key, whether one stood there or not, and beside it the search keys this record has and no other's: of those it had, one it keeps is not written again.
    fn put(&self, record: &StoredRecord) -> Result<(), FileFault> {
        let key = record.body().key();
        let table = key.table();

        let put = "INSERT INTO body (place, value) VALUES (?1, ?2) \
                   ON CONFLICT (place) DO UPDATE SET value = excluded.value RETURNING id";
        let mut put = self.transaction.prepare_cached(put).map_err(FileFault::new)?;
        let id = put.query_row(params![key.bytes(), record.body().bytes()], |row| {
            row.get(0)
        });
        let id: i64 = id.map_err(FileFault::new)?;

        let held = "SELECT place FROM search WHERE body = ?1";
        let mut held = self.transaction.prepare_cached(held).map_err(FileFault::new)?;
        let held = held.query_map([id], |row| row.get(0));
        let held = held.and_then(Iterator::collect::<rusqlite::Result<BTreeSet<_>>>);
        let held: BTreeSet<Vec<u8>> = held.map_err(FileFault::new)?;
        let has: BTreeSet<Vec<u8>> =
            record.search_keys().iter().map(|search_key| search_key.bytes(table)).collect();

        let drop = "DELETE FROM search WHERE place = ?1 AND body = ?2";
        let mut drop = self.transaction.prepare_cached(drop).map_err(FileFault::new)?;
        for place in held.difference(&has) {
            drop.execute(params![place, id]).map_err(FileFault::new)?;
        }

        let add = "INSERT INTO search (place, body) VALUES (?1, ?2)";
        let mut add = self.transaction.prepare_cached(add).map_err(FileFault::new)?;
        for place in has.difference(&held) {
            add.execute(params![place, id]).map_err(FileFault::new)?;
        }

        Ok(())
    }

    // A record's search keys go with its body, by the schema's cascade.
    fn delete(&self, key_set: &KeySet) -> Result<(), FileFault> {
        match key_set {
            KeySet::Keys(keys) => {
                let delete = "DELETE FROM body WHERE place = ?1";
                let mut delete = self.transaction.prepare_cached(delete).map_err(FileFault::new)?;
                for key in keys {
                    delete.execute([key.bytes()]).map_err(FileFault::new)?;
                }
            }
            KeySet::KeyRange { table, range } => {
                let delete = "DELETE FROM body WHERE place >= ?1 AND place < ?2";
                let mut delete = self.transaction.prepare_cached(delete).map_err(FileFault::new)?;
                let bounds = params![range.lower(*table), range.upper(*table)];
                delete.execute(bounds).map_err(FileFault::new)?;
            }
            KeySet::SearchRange { table, range } => {
                let delete = "DELETE FROM body WHERE id IN \
                              (SELECT body FROM search WHERE place >= ?1 AND place < ?2)";
                let mut delete = self.transaction.prepare_cached(delete).map_err(FileFault::new)?;
                let bounds = params![range.lower(*table), range.upper(*table)];
                delete.execute(bounds).map_err(FileFault::new)?;
            }
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::iter;
    use std::path::{Path, PathBuf};
    use std::slice;

    use rusqlite::Connection;
    use sync_conformance::corpus::{Corpus, GOLDEN_CORPUS};
    use sync_conformance::differential::generator::Draws;
    use sync_conformance::probe::load_probe_registry;
    use sync_conformance::replica::memory_host::MemoryHost;
    use sync_conformance::replica::memory_store::MemoryStore;
    use sync_conformance::scratch_folder::ScratchFolder;
    use sync_core::id::{RecordId, ReplicaId, ScopeRef};
    use sync_core::json::Json;
    use sync_replica::model::confirmed_row::ConfirmedRow;
    use sync_replica::model::device::Device;
    use sync_replica::model::device_row::DeviceRow;
    use sync_replica::model::outbox_entry::OutboxEntry;
    use sync_replica::model::reversible_act::ReversibleAct;
    use sync_replica::replica::Replica;
    use sync_replica::store::entity::Stored;
    use sync_replica::store::key::{Handle, KeyPart, Range, RowSet, Table};

    use super::*;
    use crate::file::StoreFile;

    // Every record a store of the corpus holds, rows that share one place, and texts whose bytes order otherwise than their characters: random writes of them into a file and into memory, and after each batch random selections of both.
    #[test]
    fn over_random_stores_and_selections_a_file_answers_what_a_store_in_memory_answers() {
        let replica = Replica::new(load_probe_registry().unwrap());
        let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
        let mut pool: BTreeMap<(Vec<u8>, Vec<u8>), StoredRecord> = BTreeMap::new();
        let mut pooled = |record: &StoredRecord| {
            let named = (
                record.body().key().bytes().to_vec(),
                record.body().bytes().to_vec(),
            );
            pool.insert(named, record.clone());
        };

        let corpus = Corpus::new(PathBuf::from(GOLDEN_CORPUS));
        for path in corpus.files().unwrap() {
            let file = corpus.read(&path).unwrap();
            for vector in file.vectors().unwrap_or_default() {
                let device = vector.input().get("device");
                let Some(device) = device.filter(|device| device.get("replicas").is_some()) else {
                    continue;
                };
                let mut host = MemoryHost::new(&replica);
                host.seed(Device::decode(device, replica.registry()).unwrap()).unwrap();
                host.store().records().into_iter().for_each(&mut pooled);
            }
        }

        let row_set = RowSet::new(handle.clone(), ScopeRef::new("self/probe").unwrap(), 0);
        for number in 0..60 {
            let card = format!(
                r#"{{"t":"card","id":"cardAAAA000{}","seq":1,"rc":1000,"ru":1000,"born":"1000:0:r_aaaaaaaaaaaa",
                    "life":["alive","1000:0:r_aaaaaaaaaaaa"],
                    "f":{{"title":["Card {number}","1000:0:r_aaaaaaaaaaaa"],"ord":["a{}","1000:0:r_aaaaaaaaaaaa"]}}}}"#,
                number % 10,
                number % 3
            );
            let card = Json::parse(card.as_bytes()).unwrap();
            let card = ConfirmedRow::new(row_set.clone(), replica.registry(), &card).unwrap();
            card.stored().iter().for_each(&mut pooled);
        }
        for text in [
            "",
            "\0",
            "\0\0",
            "\0\u{ff}",
            "a",
            "a\0",
            "a\0b",
            "\u{ffff}",
            "\u{10000}",
            "rack",
        ] {
            for value in 0..3 {
                let value = Json::String(format!("Draft {value}").into());
                let row = DeviceRow::new(handle.clone(), replica.registry(), "probe", text, value);
                row.stored().iter().for_each(&mut pooled);
            }
        }
        let pool: Vec<StoredRecord> = pool.into_values().collect();

        // A range every key or search key it begins with lies in: whole, past the next part, or up to it.
        let range = |draws: &mut Draws, parts: &[KeyPart<'_>]| {
            let begun = usize::try_from(draws.below(parts.len() as u64 + 1)).unwrap();
            let within = Range::new(&parts[..begun]);
            match (draws.below(3), parts.get(begun..=begun)) {
                (1, Some(next)) => within.with_after(next),
                (2, Some(next)) => within.with_through(next),
                (0..=2, _) => within,
                (_, _) => unreachable!("three ways are drawn"),
            }
        };
        let key_set = |draws: &mut Draws| {
            let record = draws.pick(&pool).unwrap();
            let key = record.body().key();
            let table = key.table();
            match (draws.below(3), draws.pick(record.search_keys())) {
                (0, _) => {
                    let named = (0..draws.below(6)).map(|_| draws.pick(&pool).unwrap());
                    KeySet::keys(named.map(|record| record.body().key().clone()).collect())
                }
                (1, Some(search_key)) => KeySet::SearchRange {
                    table,
                    range: range(draws, &search_key.parts()),
                },
                (_, _) => KeySet::key_range(table, range(draws, &key.parts())),
            }
        };

        let folder = ScratchFolder::new("random_stores").unwrap();
        let mut asked = 0;
        let mut found = 0;
        let mut stopped = 0;
        let mut met_again = 0;
        for seed in 0..20 {
            let mut draws = Draws::new(seed);
            let mut in_memory = MemoryStore::new();
            let mut writer = StoreFile::new(&folder.new_store()).open_writer().unwrap();

            for _ in 0..30 {
                let writes: Vec<StoreWrite> = (0..draws.below(40))
                    .map(|_| match draws.percent(90) {
                        true => StoreWrite::Put(draws.pick(&pool).unwrap().clone()),
                        false => StoreWrite::Delete(key_set(&mut draws)),
                    })
                    .collect();
                in_memory.apply(&writes);
                let port = StorePort::new(writer.transaction().unwrap());
                port.apply(&writes).unwrap();
                port.commit().unwrap();

                // Every table whole by its keys and by its search keys, so nothing is left that memory does not hold, and then selections as they are drawn.
                let whole = Table::ALL.into_iter().flat_map(|table| {
                    let range = Range::new(&[]);
                    [KeySet::table(table), KeySet::SearchRange { table, range }]
                });
                let mut selections: Vec<Selection> = whole.map(Selection::new).collect();
                for _ in 0..20 {
                    let key_set = key_set(&mut draws);
                    let limit = usize::try_from(draws.below(6)).unwrap();
                    selections.push(match draws.below(4) {
                        0 => Selection::new(key_set),
                        1 => Selection::first(key_set, limit, Direction::Ascending),
                        2 => Selection::first(key_set, limit, Direction::Descending),
                        _ => Selection::first(key_set, usize::MAX, Direction::Descending),
                    });
                }

                let port = StorePort::new(writer.transaction().unwrap());
                for selection in selections {
                    let answered = port.load_all(slice::from_ref(&selection)).unwrap().remove(0);
                    assert_eq!(
                        answered,
                        in_memory.load(&selection).unwrap(),
                        "{selection:?}"
                    );

                    asked += 1;
                    found += answered.bodies().len();
                    stopped += usize::from(answered.stopped());
                    let keys: BTreeSet<&Key> = answered.bodies().iter().map(Body::key).collect();
                    met_again += answered.bodies().len() - keys.len();
                }
            }
        }

        assert_eq!(
            (pool.len(), asked, found, stopped, met_again),
            (442, 26_400, 86_234, 1_995, 13_524)
        );
    }

    #[test]
    fn a_delete_by_search_key_takes_every_record_it_finds_and_no_other() {
        let folder = ScratchFolder::new("deleted_list").unwrap();
        let registry = load_probe_registry().unwrap();
        let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
        let scope = ScopeRef::new("self/probe").unwrap();
        let [emptied, kept] =
            [0, 1].map(|generation| RowSet::new(handle.clone(), scope.clone(), generation));
        let card = |row_set: &RowSet, number: usize| {
            let card = format!(
                r#"{{"t":"card","id":"card{number:04}","seq":1,"rc":1000,"ru":1000,"born":"1000:0:r_aaaaaaaaaaaa",
                    "life":["alive","1000:0:r_aaaaaaaaaaaa"],"f":{{"ord":["a1","1000:0:r_aaaaaaaaaaaa"]}}}}"#
            );
            let card = Json::parse(card.as_bytes()).unwrap();
            let card = ConfirmedRow::new(row_set.clone(), &registry, &card).unwrap();
            StoreWrite::Put(card.stored().remove(0))
        };
        let list = SearchKey::list(&emptied, "card", "ord");

        let mut writer = StoreFile::new(&folder.new_store()).open_writer().unwrap();
        let port = StorePort::new(writer.transaction().unwrap());
        let mut writes: Vec<StoreWrite> = (0..1000).map(|number| card(&emptied, number)).collect();
        writes.push(card(&kept, 0));
        port.apply(&writes).unwrap();
        port.apply(&[StoreWrite::Delete(KeySet::list(
            Table::ConfirmedRow,
            list,
            None,
        ))])
        .unwrap();

        let left =
            port.load_all(&[Selection::new(KeySet::table(Table::ConfirmedRow))]).unwrap().remove(0);
        let left: Vec<&Key> = left.bodies().iter().map(Body::key).collect();
        let StoreWrite::Put(kept) = card(&kept, 0) else {
            unreachable!("a card is put");
        };
        assert_eq!(left, [kept.body().key()]);
    }

    // An act is found by each record it read before it changed it.
    #[test]
    fn a_record_that_is_put_again_is_found_by_none_of_the_search_keys_it_lost() {
        let folder = ScratchFolder::new("lost_search_keys").unwrap();
        let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
        let scope = ScopeRef::new("self/probe").unwrap();
        let act = |cards: usize| {
            let preimages = (0..cards).map(|number| {
                format!(
                    r#"{{"target":{{"scope":"self/probe","t":"card","id":"card{number:04}","slot":{{"kind":"field","name":"title"}}}},
                        "value":null,"rowSeq":null,"epoch":null}}"#
                )
            });
            let preimages: Vec<String> = preimages.collect();
            let act = format!(
                r#"{{"version":1,"actId":"g_big_task","retained":true,"sourceEntries":[{{
                    "localId":"g_big_task/0","originScope":"self/probe","recipes":[],"preimages":[{}],
                    "written":[],"attempts":[]}}]}}"#,
                preimages.join(",")
            );
            let act = ReversibleAct::new(handle.clone(), &Json::parse(act.as_bytes()).unwrap());
            StoreWrite::Put(act.unwrap().stored().remove(0))
        };

        let mut writer = StoreFile::new(&folder.new_store()).open_writer().unwrap();
        let port = StorePort::new(writer.transaction().unwrap());
        let cards_it_is_found_by = || {
            let found = (0..1000).filter(|number| {
                let card = RecordId::named(&format!("card{number:04}"));
                let preimages = KeySet::preimages(&handle, &scope, "card", &card);
                !port.load_all(&[Selection::new(preimages)]).unwrap()[0].bodies().is_empty()
            });
            found.collect::<Vec<i32>>()
        };

        port.apply(&[act(1000)]).unwrap();
        assert_eq!(cards_it_is_found_by().len(), 1000);

        port.apply(&[act(2)]).unwrap();
        assert_eq!(cards_it_is_found_by(), [0, 1]);
    }

    // One gesture creates a thousand cards, so the index meets its entry at each: a copy for each would be a thousand times what the store holds.
    #[test]
    fn a_record_a_walk_meets_at_many_search_keys_is_one_body_in_its_answer() {
        let folder = ScratchFolder::new("met_often").unwrap();
        let registry = load_probe_registry().unwrap();
        let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
        let cards: Vec<String> = (0..1000)
            .map(|number| {
                format!(
                    r#"{{"t":"card","id":"card{number:04}","born":"5000:0:r_aaaaaaaaaaaa","life":["alive","5000:0:r_aaaaaaaaaaaa"]}}"#
                )
            })
            .collect();
        let entry = format!(
            r#"{{"localId":"g_big_task/0","gestureId":"g_big_task","lineage":"John Doe","scope":"self/probe","state":"ready",
                "commitOrder":1,"releaseAt":0,"stamp":"5000:0:r_aaaaaaaaaaaa",
                "intent":{{"scope":"self/probe","gestureId":"g_big_task","d":[{}]}}}}"#,
            cards.join(",")
        );
        let entry = Json::parse(entry.as_bytes()).unwrap();
        let entry = OutboxEntry::new(handle.clone(), &registry, &entry).unwrap();

        let mut writer = StoreFile::new(&folder.new_store()).open_writer().unwrap();
        let port = StorePort::new(writer.transaction().unwrap());
        let writes: Vec<StoreWrite> = entry.stored().into_iter().map(StoreWrite::Put).collect();
        port.apply(&writes).unwrap();

        // By one range of their type, and by a range for each of them by its name.
        let scope = ScopeRef::new("self/probe").unwrap();
        let by_name = (0..1000).map(|number| {
            let card = RecordId::named(&format!("card{number:04}"));
            KeySet::touching_in(&handle, "card", &card, &scope)
        });
        let ranges = iter::once(KeySet::touching_type(&handle, "card")).chain(by_name);
        let touching: Vec<Selection> = ranges.map(Selection::new).collect();
        let answered = port.load_all(&touching).unwrap();

        let met: Vec<&Body> = answered.iter().flat_map(Answered::bodies).collect();
        let held: BTreeSet<*const u8> = met.iter().map(|body| body.bytes().as_ptr()).collect();
        assert_eq!((met.len(), held.len()), (2000, 1));
    }

    #[test]
    fn a_walk_goes_its_own_way_through_a_file_that_holds_its_bodies_in_another_order() {
        let folder = ScratchFolder::new("other_order").unwrap();
        let registry = load_probe_registry().unwrap();
        let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
        let row_set = RowSet::new(handle, ScopeRef::new("self/probe").unwrap(), 0);
        let card = |number: usize, title: &str| {
            let card = format!(
                r#"{{"t":"card","id":"card{number}","seq":1,"rc":1000,"ru":1000,"born":"1000:0:r_aaaaaaaaaaaa",
                    "life":["alive","1000:0:r_aaaaaaaaaaaa"],
                    "f":{{"title":["{title}","1000:0:r_aaaaaaaaaaaa"],"ord":["a{}","1000:0:r_aaaaaaaaaaaa"]}}}}"#,
                number / 3
            );
            let card = Json::parse(card.as_bytes()).unwrap();
            ConfirmedRow::new(row_set.clone(), &registry, &card).unwrap().stored().remove(0)
        };
        let cards = [1, 2, 3, 4, 5].map(|number| card(number, &format!("Card {number}")));

        // One file is written in the order of the keys. The other backwards, with one card changed since and one deleted and put again.
        let in_order = folder.new_store();
        let backwards = folder.new_store();
        let put = |record: &StoredRecord| StoreWrite::Put(record.clone());
        let deleted = KeySet::keys([cards[2].body().key().clone()].into());
        let written_backwards = [
            put(&cards[4]),
            put(&cards[3]),
            put(&cards[2]),
            put(&card(2, "First draft")),
            put(&cards[0]),
            StoreWrite::Delete(deleted),
            put(&cards[1]),
            put(&cards[2]),
        ];
        for (path, writes) in [
            (&in_order, cards.each_ref().map(put).to_vec()),
            (&backwards, written_backwards.to_vec()),
        ] {
            let mut writer = StoreFile::new(path).open_writer().unwrap();
            let port = StorePort::new(writer.transaction().unwrap());
            port.apply(&writes).unwrap();
            port.commit().unwrap();
        }

        let held = |path: &Path| {
            let connection = Connection::open(path).unwrap();
            let places = "SELECT place FROM body WHERE length(place) > 1 ORDER BY id";
            let mut places = connection.prepare(places).unwrap();
            let places = places.query_map([], |row| row.get::<_, Vec<u8>>(0)).unwrap();
            let keys = places.map(|place| Key::read(&place.unwrap()).unwrap());
            keys.map(|key| key.text(4, "a record's id").unwrap().into_owned())
                .collect::<Vec<String>>()
        };
        assert_eq!(
            [held(&in_order), held(&backwards)],
            [
                [
                    r#""card1""#,
                    r#""card2""#,
                    r#""card3""#,
                    r#""card4""#,
                    r#""card5""#
                ],
                [
                    r#""card5""#,
                    r#""card4""#,
                    r#""card2""#,
                    r#""card1""#,
                    r#""card3""#
                ],
            ]
        );

        // By their keys, by the list of their places, where two share one, and by name.
        let list = SearchKey::list(&row_set, "card", "ord");
        let by_key = KeySet::row_set(&row_set);
        let by_place = KeySet::list(Table::ConfirmedRow, list, None);
        let named = cards.iter().step_by(2).map(|card| card.body().key().clone());
        let selections = [
            Selection::new(by_key.clone()),
            Selection::first(by_key.clone(), 2, Direction::Descending),
            Selection::new(by_place.clone()),
            Selection::first(by_place.clone(), 2, Direction::Descending),
            Selection::new(KeySet::keys(named.collect())),
        ];
        let answers = |path: &Path| {
            let mut reader = StoreFile::new(path).open_reader().unwrap();
            let port = StorePort::new(reader.transaction().unwrap());
            port.load_all(&selections).map_err(|fault| fault.to_string())
        };
        let answered = answers(&in_order).unwrap();
        let numbers = answered.iter().map(|answered| {
            let numbers = answered
                .bodies()
                .iter()
                .map(|body| cards.iter().position(|card| card.body() == body).unwrap() + 1);
            numbers.collect::<Vec<usize>>()
        });
        assert_eq!(
            numbers.collect::<Vec<Vec<usize>>>(),
            [
                vec![1, 2, 3, 4, 5],
                vec![5, 4],
                vec![1, 2, 3, 4, 5],
                vec![5, 4],
                vec![1, 3, 5]
            ]
        );
        assert_eq!(answers(&backwards).unwrap(), answered);

        // The second card's key is cut short, and the fourth's goes on past its end: each walk names the one it meets first.
        let second = cards[1].body().key().bytes();
        let fourth = cards[3].body().key().bytes();
        for path in [&in_order, &backwards] {
            let connection = Connection::open(path).unwrap();
            let damage = "UPDATE body SET place = ?2 WHERE place = ?1";
            let cut = params![second, second[..second.len() - 1].to_vec()];
            let longer = params![fourth, [fourth, b"?"].concat()];
            assert_eq!(connection.execute(damage, cut), Ok(1));
            assert_eq!(connection.execute(damage, longer), Ok(1));
        }
        let faults = |path: &Path| {
            let mut reader = StoreFile::new(path).open_reader().unwrap();
            let port = StorePort::new(reader.transaction().unwrap());
            [&by_key, &by_place].map(|key_set| {
                [Direction::Ascending, Direction::Descending].map(|direction| {
                    let selection = Selection::first(key_set.clone(), 5, direction);
                    port.load_all(&[selection]).unwrap_err().to_string()
                })
            })
        };
        let cut = "the file holds what is no key: the bytes are no key from byte 65";
        let longer = "the file holds what is no key: the bytes are no key from byte 74";
        assert_eq!(faults(&in_order), [[cut, longer], [cut, longer]]);
        assert_eq!(faults(&backwards), [[cut, longer], [cut, longer]]);
    }

    // The file holds two cards and a body of many pages, from the build before SQLite lost its JSON, its dates and three parts more.
    #[test]
    fn a_store_that_an_earlier_sqlite_wrote_is_read_and_written_on() {
        let folder = ScratchFolder::new("earlier_sqlite").unwrap();
        let path = folder.new_store();
        fs::write(&path, include_bytes!("../tests/fixtures/earlier_sqlite.db")).unwrap();
        let registry = load_probe_registry().unwrap();
        let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
        let row_set = RowSet::new(handle, ScopeRef::new("self/probe").unwrap(), 0);
        let in_order = KeySet::list(
            Table::ConfirmedRow,
            SearchKey::list(&row_set, "card", "ord"),
            None,
        );
        let card = |id: &str, title: &str, place: &str| {
            let card = format!(
                r#"{{"t":"card","id":"{id}","seq":1,"rc":1000,"ru":1000,"born":"1000:0:r_aaaaaaaaaaaa",
                    "life":["alive","1000:0:r_aaaaaaaaaaaa"],
                    "f":{{"title":["{title}","1000:0:r_aaaaaaaaaaaa"],"ord":["{place}","1000:0:r_aaaaaaaaaaaa"]}}}}"#
            );
            let card = Json::parse(card.as_bytes()).unwrap();
            ConfirmedRow::new(row_set.clone(), &registry, &card).unwrap().stored().remove(0)
        };
        let photo = "photo ".repeat(2_000);
        let held = [
            card("card0001", "First card", "a0"),
            card("card0002", &photo, "a1"),
            card("card0003", "Third card", "a2"),
        ];
        let bodies = |port: &StorePort<'_>| {
            let answered = port.load_all(&[Selection::new(in_order.clone())]).unwrap().remove(0);
            answered.bodies().to_vec()
        };

        let mut writer = StoreFile::new(&path).open_writer().unwrap();
        let port = StorePort::new(writer.transaction().unwrap());
        assert_eq!(
            bodies(&port),
            held.each_ref().map(|card| card.body().clone())
        );

        let changed = card("card0001", "Changed card", "a3");
        let added = card("card0004", "Added card", "a1V");
        let photo_key = held[1].body().key().clone();
        port.apply(&[
            StoreWrite::Put(changed.clone()),
            StoreWrite::Put(added.clone()),
            StoreWrite::Delete(KeySet::keys([photo_key].into())),
        ])
        .unwrap();
        port.commit().unwrap();
        drop(writer);

        let mut writer = StoreFile::new(&path).open_writer().unwrap();
        let port = StorePort::new(writer.transaction().unwrap());
        let left = [&added, &held[2], &changed].map(|card| card.body().clone());
        assert_eq!(bodies(&port), left);
        drop(port);
        drop(writer);

        let whole = Connection::open(&path).unwrap();
        let whole: String =
            whole.query_row("PRAGMA integrity_check", [], |row| row.get(0)).unwrap();
        assert_eq!(whole, "ok");
    }

    // The proof that a body is not read is one that cannot be: each page a photo spills into points past the file's end.
    #[test]
    fn no_neighbour_of_a_photo_is_found_by_reading_the_photo() {
        let folder = ScratchFolder::new("photo").unwrap();
        let path = folder.new_store();
        let registry = load_probe_registry().unwrap();
        let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
        let row_set = RowSet::new(handle, ScopeRef::new("self/probe").unwrap(), 0);
        let card = |number: usize, title: &str, place: &str| {
            let card = format!(
                r#"{{"t":"card","id":"card000{number}","seq":1,"rc":1000,"ru":1000,"born":"1000:0:r_aaaaaaaaaaaa",
                    "life":["alive","1000:0:r_aaaaaaaaaaaa"],
                    "f":{{"title":["{title}","1000:0:r_aaaaaaaaaaaa"],"ord":["{place}","1000:0:r_aaaaaaaaaaaa"]}}}}"#
            );
            let card = Json::parse(card.as_bytes()).unwrap();
            ConfirmedRow::new(row_set.clone(), &registry, &card).unwrap().stored().remove(0)
        };

        // The photo stands in the middle of the keys and of the places, and shares its place with two others.
        let photo = card(3, &"photo ".repeat(1_000_000), "a1");
        let before = [card(1, "First card", "a0"), card(2, "Second card", "a1")];
        let after = [card(4, "Fourth card", "a1"), card(5, "Fifth card", "a2")];
        let records = [&before[0], &before[1], &photo, &after[0], &after[1]];
        let mut writer = StoreFile::new(&path).open_writer().unwrap();
        let port = StorePort::new(writer.transaction().unwrap());
        port.apply(&records.map(|record| StoreWrite::Put(record.clone()))).unwrap();
        port.commit().unwrap();
        drop(writer);

        let spilled: Vec<u32> = {
            let connection = Connection::open(&path).unwrap();
            let pages = "SELECT pageno FROM dbstat WHERE name = 'body' AND pagetype = 'overflow'";
            let mut pages = connection.prepare(pages).unwrap();
            let pages = pages.query_map([], |row| row.get(0)).unwrap();
            pages.map(Result::unwrap).collect()
        };
        let mut bytes = fs::read(&path).unwrap();
        for page in &spilled {
            let next_page = (*page as usize - 1) * 4096;
            bytes[next_page..next_page + 4].copy_from_slice(&u32::MAX.to_be_bytes());
        }
        fs::write(&path, bytes).unwrap();

        let mut writer = StoreFile::new(&path).open_writer().unwrap();
        let port = StorePort::new(writer.transaction().unwrap());
        let found = |key_set: KeySet, limit: usize, direction: Direction| {
            let answered = port.load_all(&[Selection::first(key_set, limit, direction)]);
            let titles = answered.map(|answered| {
                let titles = answered[0].bodies().iter().map(|body| {
                    let row = body.json().unwrap();
                    let title = row.get("f").and_then(|fields| fields.get("title")).unwrap();
                    title.as_array().unwrap()[0].as_str().unwrap().to_string()
                });
                titles.collect::<Vec<String>>()
            });
            titles.map_err(|fault| fault.to_string())
        };
        let named = |records: &[StoredRecord]| {
            let keys = records.iter().map(|record| record.body().key().clone());
            KeySet::keys(keys.collect())
        };
        let by_key = || KeySet::row_set(&row_set);
        let by_place = || {
            KeySet::list(
                Table::ConfirmedRow,
                SearchKey::list(&row_set, "card", "ord"),
                None,
            )
        };

        let first_two = Ok(vec!["First card".to_string(), "Second card".to_string()]);
        let last_two = Ok(vec!["Fifth card".to_string(), "Fourth card".to_string()]);
        let read = Err("the file is damaged (SQLite's 11)".to_string());
        assert_eq!(found(named(&before), 5, Direction::Ascending), first_two);
        assert_eq!(found(by_key(), 2, Direction::Ascending), first_two);
        assert_eq!(found(by_key(), 2, Direction::Descending), last_two);
        assert_eq!(found(by_place(), 2, Direction::Ascending), first_two);
        assert_eq!(found(by_place(), 2, Direction::Descending), last_two);
        assert_eq!(found(by_place(), 3, Direction::Ascending), read);
        assert!(spilled.len() > 1_000);
    }
}

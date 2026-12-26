use std::path::Path;

use rusqlite::{OptionalExtension, params};

use crate::connections::Writer;
use crate::errors::{CallError, FileFault, OpenError, WriteError};
use crate::file::{DatabaseFile, FileKind};
use crate::lane::Lane;

// A value under a key, both bytes: what they say and in which order the keys stand is their writer's to choose.
#[derive(Clone, PartialEq, Eq)]
pub struct Entry {
    key: Vec<u8>,
    value: Vec<u8>,
}

impl Entry {
    pub fn new(key: &[u8], value: &[u8]) -> Self {
        Self {
            key: key.into(),
            value: value.into(),
        }
    }

    pub fn key(&self) -> &[u8] {
        &self.key
    }

    pub fn value(&self) -> &[u8] {
        &self.value
    }
}

// One write to a table.
pub enum EntryWrite {
    // The entry under its key, in place of one that stands there.
    Put(Entry),
    // A new entry. Where one stands under its key already, nothing of the whole write is written, so two that chose one key do not lose either's.
    Add(Entry),
    // No entry under the key, whether one stood there or not.
    Delete { key: Vec<u8> },
}

// A file of entries that belong to the phone and to no product's store, called from any thread.
pub struct KeyedTable {
    lane: Lane,
}

impl KeyedTable {
    // The layout of the one table below, a count of its own beside the replica's.
    const LAYOUT: u64 = 1;

    // The key is found by an index that holds no value.
    const TABLES: &'static str = "
        CREATE TABLE IF NOT EXISTS entry (
            key BLOB NOT NULL PRIMARY KEY,
            value BLOB NOT NULL
        ) STRICT;";

    // Opens the table, or makes it where its file holds nothing.
    pub fn new(path: &Path) -> Result<Self, OpenError> {
        let kind = FileKind::new(*b"keys", Self::LAYOUT, Self::TABLES);
        let lane = Lane::new(DatabaseFile::new(path, kind))?;
        Ok(Self { lane })
    }

    // The value under a key, or none.
    pub fn value(&self, key: &[u8]) -> Result<Option<Vec<u8>>, CallError<FileFault>> {
        self.lane.read(|reader| {
            let transaction = reader.transaction()?;
            let found = "SELECT value FROM entry WHERE key = ?1";
            let found = transaction.query_row(found, [key], |row| row.get(0));
            found.optional().map_err(FileFault::new)
        })
    }

    // The first entries whose keys begin so, in the order of their keys' bytes and no more than the limit.
    pub fn entries(
        &self,
        beginning: &[u8],
        limit: usize,
    ) -> Result<Vec<Entry>, CallError<FileFault>> {
        self.lane.read(|reader| {
            let transaction = reader.transaction()?;
            let walk = "SELECT key, value FROM entry WHERE key >= ?1 ORDER BY key LIMIT ?2";
            let mut walk = transaction.prepare(walk).map_err(FileFault::new)?;
            let limit = i64::try_from(limit).unwrap_or(i64::MAX);
            let mut rows = walk.query(params![beginning, limit]).map_err(FileFault::new)?;

            // The keys that begin so stand together, so the first that does not ends the walk.
            let mut entries = Vec::new();
            while let Some(row) = rows.next().map_err(FileFault::new)? {
                let key: Vec<u8> = row.get(0).map_err(FileFault::new)?;
                if !key.starts_with(beginning) {
                    break;
                }
                let value = row.get(1).map_err(FileFault::new)?;
                entries.push(Entry { key, value });
            }
            Ok(entries)
        })
    }

    // Every write in its order and in one turn, or none of them. Where the commit itself failed, which of the two is not known.
    pub fn write(&self, writes: &[EntryWrite]) -> Result<(), CallError<WriteError>> {
        let failed = |error| WriteError::File(FileFault::new(error));

        self.lane.write(|writer| {
            let transaction = writer.transaction().map_err(WriteError::File)?;

            for (place, write) in writes.iter().enumerate() {
                match write {
                    EntryWrite::Put(Entry { key, value }) => {
                        let put = "INSERT INTO entry (key, value) VALUES (?1, ?2) \
                                   ON CONFLICT (key) DO UPDATE SET value = excluded.value";
                        transaction.execute(put, [key, value]).map_err(failed)?;
                    }
                    EntryWrite::Add(Entry { key, value }) => {
                        let add = "INSERT INTO entry (key, value) VALUES (?1, ?2) \
                                   ON CONFLICT (key) DO NOTHING";
                        if transaction.execute(add, [key, value]).map_err(failed)? == 0 {
                            return Err(WriteError::Taken { write: place });
                        }
                    }
                    EntryWrite::Delete { key } => {
                        let delete = "DELETE FROM entry WHERE key = ?1";
                        transaction.execute(delete, [key]).map_err(failed)?;
                    }
                }
            }

            Writer::commit(transaction).map_err(WriteError::File)
        })
    }

    // Leaves nothing in the file's log of what the writes before removed, which whoever removed what must not stay on the phone asks for.
    pub fn empty_log(&self) -> Result<(), CallError<FileFault>> {
        self.lane.empty_log()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Barrier;
    use std::{fs, iter, thread};

    use rusqlite::Connection;
    use sync_conformance::scratch_folder::ScratchFolder;

    use super::*;
    use crate::failing::FailingDisk;
    use crate::file::StoreFile;
    use crate::killing::{DoomedWrite, KilledWrites};

    fn put(key: &str, value: &str) -> EntryWrite {
        EntryWrite::Put(Entry::new(key.as_bytes(), value.as_bytes()))
    }

    fn add(key: &str, value: &str) -> EntryWrite {
        EntryWrite::Add(Entry::new(key.as_bytes(), value.as_bytes()))
    }

    fn delete(key: &str) -> EntryWrite {
        EntryWrite::Delete { key: key.into() }
    }

    // The entries a table answers, as `key=value`.
    fn told(table: &KeyedTable, beginning: &str, limit: usize) -> Vec<String> {
        let entries = table.entries(beginning.as_bytes(), limit).unwrap();
        let told = entries.iter().map(|entry| {
            let key = str::from_utf8(entry.key()).unwrap();
            let value = str::from_utf8(entry.value()).unwrap();
            format!("{key}={value}")
        });
        told.collect()
    }

    #[test]
    fn entries_are_found_by_how_their_keys_begin_in_the_order_of_their_bytes() {
        let folder = ScratchFolder::new("entries").unwrap();
        let table = KeyedTable::new(&folder.new_store()).unwrap();
        let written = [
            put("task/2", "Small task"),
            put("task/10", "Big task"),
            put("task", "No task"),
            put("tasks", "All tasks"),
            put("note", "First note"),
            put("note", "Second note"),
            delete("nothing"),
        ];
        table.write(&written).unwrap();
        // No key follows every key that begins with the greatest byte.
        let greatest = EntryWrite::Put(Entry::new(&[0xff, 0xff, 1], b"Last entry"));
        table.write(&[greatest]).unwrap();

        assert_eq!(
            told(&table, "task/", 10),
            ["task/10=Big task", "task/2=Small task"]
        );
        assert_eq!(told(&table, "task/", 1), ["task/10=Big task"]);
        assert_eq!(
            told(&table, "", 3),
            ["note=Second note", "task=No task", "task/10=Big task"]
        );
        assert_eq!(told(&table, "task/3", 10), [""; 0]);
        assert_eq!(told(&table, "tasks", 10), ["tasks=All tasks"]);
        assert_eq!(
            table.entries(&[0xff], 10).unwrap()[0].value(),
            b"Last entry"
        );
        assert_eq!(table.entries(b"", 10).unwrap().len(), 6);
        assert_eq!(table.value(b"note"), Ok(Some(b"Second note".to_vec())));
        assert_eq!(table.value(b"nothing"), Ok(None));
    }

    #[test]
    fn an_added_entry_whose_key_is_taken_leaves_nothing_of_its_write() {
        let folder = ScratchFolder::new("taken").unwrap();
        let table = KeyedTable::new(&folder.new_store()).unwrap();
        table.write(&[add("task/1", "Original task"), put("note", "First note")]).unwrap();
        let before = told(&table, "", 10);

        let writes = [
            put("task/2", "Big task"),
            delete("note"),
            add("task/1", "Small task"),
        ];
        let taken = table.write(&writes);
        let after = told(&table, "", 10);
        // What the same write deletes before it leaves its key free.
        let moved = table.write(&[delete("task/1"), add("task/1", "Small task")]);

        let taken = taken.unwrap_err();
        assert_eq!(taken, CallError::Failed(WriteError::Taken { write: 2 }));
        assert_eq!(taken.to_string(), "the key of write 2 is taken already");
        assert_eq!(after, before);
        assert_eq!(moved, Ok(()));
        assert_eq!(told(&table, "task/", 10), ["task/1=Small task"]);
    }

    #[test]
    fn a_products_store_is_no_table_and_a_table_is_no_products_store() {
        let folder = ScratchFolder::new("kinds").unwrap();
        let store = folder.new_store();
        let table = folder.new_store();
        StoreFile::new(&store).open_writer().unwrap();
        KeyedTable::new(&table).unwrap();
        let newer = folder.new_store();
        fs::copy(&table, &newer).unwrap();
        Connection::open(&newer).unwrap().pragma_update(None, "user_version", 2).unwrap();
        let before = [&store, &table].map(|path| fs::read(path).unwrap());

        let store_as_table = KeyedTable::new(&store).err();
        let table_as_store = StoreFile::new(&table).open_writer().err();
        let newer_table = KeyedTable::new(&newer).err();

        let foreign = |letters: &[u8; 4]| OpenError::Foreign {
            application: i32::from_be_bytes(*letters).into(),
        };
        assert_eq!(
            [store_as_table, table_as_store],
            [b"sync", b"keys"].map(|a| Some(foreign(a)))
        );
        assert_eq!(newer_table, Some(OpenError::Layout { found: 2, reads: 1 }));
        assert!([&store, &table].map(|path| fs::read(path).unwrap()) == before);
    }

    // What is written in place of a value, deleted, or refused with its whole write is searched for in the bytes of the file and of its log.
    #[test]
    fn what_a_write_removed_is_in_neither_file_once_the_log_is_emptied() {
        let folder = ScratchFolder::new("removed_entries").unwrap();
        let path = folder.new_store();
        let table = KeyedTable::new(&path).unwrap();
        let found = |words: &str| {
            [path.clone(), path.with_extension("db-wal")].map(|file| {
                let bytes = fs::read(file).unwrap();
                bytes.windows(words.len()).filter(|window| *window == words.as_bytes()).count()
            })
        };

        let written: Vec<EntryWrite> = (100..300)
            .map(|number| put(&format!("secret/{number}"), &"Dear diary ".repeat(number)))
            .chain([put("note", "Dear diary"), put("task", "Big task")])
            .collect();
        table.write(&written).unwrap();
        let removed: Vec<EntryWrite> = (100..300)
            .map(|number| delete(&format!("secret/{number}")))
            .chain([put("note", "Small note")])
            .collect();
        table.write(&removed).unwrap();
        table.write(&[put("refused", "Dear diary"), add("task", "Big task")]).unwrap_err();
        let [_, in_log] = found("Dear diary");

        table.empty_log().unwrap();

        assert!(in_log > 0);
        assert_eq!(found("Dear diary"), [0, 0]);
        assert_eq!(found("secret/"), [0, 0]);
        assert_eq!(told(&table, "", 10), ["note=Small note", "task=Big task"]);
    }

    // Two threads add under the next number either thinks is free, and ask again with a greater one where it is taken. Once each has added one, so that one of the two has met a taken key, a third takes from the front, a few at a time, and deletes what it took.
    #[test]
    fn two_that_append_beside_one_that_takes_lose_and_double_nothing() {
        let folder = ScratchFolder::new("appended").unwrap();
        let table = KeyedTable::new(&folder.new_store()).unwrap();
        let begun = Barrier::new(3);
        let appends = |writer: &str| {
            let mut number = 0;
            for event in 100..400 {
                loop {
                    let key = format!("event/{number:08}");
                    number += 1;
                    match table.write(&[add(&key, &format!("{writer} {event}"))]) {
                        Ok(()) => break,
                        Err(CallError::Failed(WriteError::Taken { write: 0 })) => {}
                        Err(error) => panic!("an append ended otherwise: {error}"),
                    }
                }
                if event == 100 {
                    begun.wait();
                }
            }
        };
        let takes = || {
            let front = table.entries(b"event/", 7).unwrap();
            let taken: Vec<EntryWrite> = front
                .iter()
                .map(|entry| EntryWrite::Delete {
                    key: entry.key().into(),
                })
                .collect();
            table.write(&taken).unwrap();
            front
        };

        let mut events = thread::scope(|scope| {
            let writers = ["first", "second"].map(|writer| scope.spawn(move || appends(writer)));
            begun.wait();
            let mut events = Vec::new();
            while !writers.iter().all(|writer| writer.is_finished()) {
                events.extend(takes());
            }
            events
        });
        events.extend(
            iter::repeat_with(takes).take(600).take_while(|front| !front.is_empty()).flatten(),
        );

        let events: Vec<&str> =
            events.iter().map(|entry| str::from_utf8(entry.value()).unwrap()).collect();
        let of_writer = |writer: &str| {
            let of_writer = events.iter().copied().filter(|event| event.starts_with(writer));
            of_writer.collect::<Vec<&str>>().join(" ")
        };
        let appended = |writer: &str| {
            let appended = (100..400).map(|event| format!("{writer} {event}"));
            appended.collect::<Vec<String>>().join(" ")
        };
        assert_eq!(events.len(), 600);
        assert_eq!(of_writer("first"), appended("first"));
        assert_eq!(of_writer("second"), appended("second"));
    }

    // A write of six entries: put new and in place of another, added, and deleted, two of them larger than a page.
    fn write_of_six() -> [EntryWrite; 6] {
        [
            put("task/1", "Big task"),
            put("note", &"Second note ".repeat(1_000)),
            delete("task/2"),
            add("task/3", &"Small task ".repeat(1_000)),
            delete("setting"),
            put("task/2", "Original task"),
        ]
    }

    #[test]
    #[ignore = "it stops in the middle of a write until it is killed: the test below runs it, in processes of its own"]
    fn a_write_that_waits_to_be_killed() {
        let doomed = DoomedWrite::new();
        let table = KeyedTable::new(doomed.store()).unwrap();

        let counted = table.lane.write::<(), FileFault>(|writer| {
            doomed.count(writer.connection());
            Ok(())
        });
        counted.unwrap();
        table.write(&write_of_six()).unwrap();
        DoomedWrite::wait();
    }

    // Killed as each statement of the write is about to run, the commit the last of them, and once more after it.
    #[test]
    fn a_process_killed_at_any_statement_of_a_write_leaves_all_of_it_or_none() {
        let folder = ScratchFolder::new("killed_writes").unwrap();
        let entries = |path: &Path| {
            let store = Connection::open(path).unwrap();
            let sound: String =
                store.query_row("PRAGMA integrity_check", [], |row| row.get(0)).unwrap();
            assert_eq!(sound, "ok");
            drop(store);
            told(&KeyedTable::new(path).unwrap(), "", 10)
        };

        let seeded = folder.new_store();
        let first = [
            put("note", "First note"),
            put("task/2", "Small task"),
            put("setting", "on"),
        ];
        KeyedTable::new(&seeded).unwrap().write(&first).unwrap();
        let before = entries(&seeded);

        let whole = folder.new_store();
        fs::copy(&seeded, &whole).unwrap();
        let table = KeyedTable::new(&whole).unwrap();
        let statements = table.lane.write::<_, FileFault>(|writer| {
            Ok(KilledWrites::watch_statements(writer.connection()))
        });
        table.write(&write_of_six()).unwrap();
        drop(table);
        let after = entries(&whole);

        let waiting = "keyed_table::tests::a_write_that_waits_to_be_killed";
        let killed = KilledWrites::new(statements.unwrap(), waiting, &seeded, &folder);
        let stood = killed.stores().iter().map(|(store, _)| {
            let stands = entries(store);
            (stands == before, stands == after)
        });

        let mut expected = vec![(true, false); 8];
        expected.push((false, true));
        assert_eq!(killed.statements().len(), 8);
        assert_eq!(stood.collect::<Vec<(bool, bool)>>(), expected);
    }

    #[test]
    #[ignore = "its disk fails: the test below runs it, in a process of its own"]
    fn a_write_whose_commit_is_not_synced() {
        let folder = ScratchFolder::new("unsynced_write").unwrap();
        let path = folder.new_store();
        let table = KeyedTable::new(&path).unwrap();
        table.write(&[put("note", "First note")]).unwrap();

        let disk = FailingDisk::new(&path);
        disk.fail_syncs();
        let met = table.write(&[put("note", "Second note"), add("task", "Big task")]);
        disk.mend();
        let next = KeyedTable::new(&path).unwrap();

        assert_eq!(
            met,
            Err(CallError::Unsettled(FileFault::Unsettled { code: 1034 }))
        );
        assert_eq!(told(&next, "", 10), ["note=Second note", "task=Big task"]);
    }

    #[test]
    fn a_write_whose_commit_failed_is_said_to_be_unsettled() {
        let folder = ScratchFolder::new("runs_unsynced_write").unwrap();
        FailingDisk::run(
            "keyed_table::tests::a_write_whose_commit_is_not_synced",
            &folder,
        );
    }

    #[test]
    #[ignore = "its disk fails: the test below runs it, in a process of its own"]
    fn writes_behind_one_that_was_not_synced() {
        let folder = ScratchFolder::new("behind_unsynced_write").unwrap();
        let path = folder.new_store();
        let disk = FailingDisk::new(&path);
        disk.keep_apart_what_reaches_it();

        let stopped = KeyedTable::new(&path).unwrap();
        stopped.write(&[put("note", "First note")]).unwrap();
        disk.fail_next_sync();
        stopped.write(&[add("task/0", "Big task")]).unwrap_err();
        drop(stopped);

        let next = KeyedTable::new(&path).unwrap();
        for task in 1..=9 {
            next.write(&[add(&format!("task/{task}"), "Small task")]).unwrap();
        }
        let answered = told(&next, "", 20);
        let cut = KeyedTable::new(&disk.as_after_a_cut(&folder)).unwrap();

        assert_eq!(answered.len(), 11);
        assert_eq!(told(&cut, "", 20), answered);
    }

    #[test]
    fn writes_behind_one_that_an_opening_showed_stand_after_a_cut_of_the_power() {
        let folder = ScratchFolder::new("runs_behind_unsynced_write").unwrap();
        FailingDisk::run(
            "keyed_table::tests::writes_behind_one_that_was_not_synced",
            &folder,
        );
    }
}

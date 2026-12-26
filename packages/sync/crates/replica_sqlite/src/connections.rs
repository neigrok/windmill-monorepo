use rusqlite::{Connection, TransactionBehavior, ffi};
use sync_replica::call::Query;
use sync_replica::outcome::Answer;
use sync_replica::replica::Replica;

use crate::errors::{FileFault, TurnError};
use crate::port::StorePort;
use crate::turn::Turn;

// The one connection that writes a store.
pub struct Writer {
    connection: Connection,
}

impl Writer {
    pub(crate) fn new(connection: Connection) -> Self {
        Self { connection }
    }

    // A turn that may decide.
    pub fn turn<'t>(&'t mut self, replica: &'t Replica) -> Result<Turn<'t>, FileFault> {
        let port = self.port()?;
        Ok(Turn::new(replica, port))
    }

    // A transaction that takes the store's one write as it begins, so nothing it reads is changed by another before it commits.
    pub(crate) fn port(&mut self) -> Result<StorePort<'_>, FileFault> {
        let immediate = TransactionBehavior::Immediate;
        let transaction = self.connection.transaction_with_behavior(immediate);
        transaction.map(StorePort::new).map_err(FileFault::new)
    }

    // Moves the log into the store's file and leaves the log empty. Until then the log holds what earlier turns wrote, so a host asks for this once a turn has removed what must not stay on the device. It waits for each reader's turn to end, and is `Busy` where one outlasts the wait.
    pub fn empty_log(&mut self) -> Result<(), FileFault> {
        let moved = "PRAGMA wal_checkpoint(TRUNCATE)";
        let blocked = self.connection.query_row(moved, [], |row| row.get(0));
        let blocked: bool = blocked.map_err(FileFault::new)?;

        match blocked {
            true => Err(FileFault::Busy {
                code: ffi::SQLITE_BUSY,
            }),
            false => Ok(()),
        }
    }
}

// A connection that only reads, beside the one that writes.
pub struct Reader {
    connection: Connection,
}

impl Reader {
    pub(crate) fn new(connection: Connection) -> Self {
        Self { connection }
    }

    // One query over one state of the store, whatever is written meanwhile.
    pub fn read(&mut self, replica: &Replica, query: &Query) -> Result<Answer, TurnError> {
        let transaction = self.connection.transaction();
        let port = transaction.map(StorePort::new).map_err(FileFault::new);

        Turn::new(replica, port.map_err(TurnError::File)?).read(query)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;
    use std::time::Duration;

    use sync_conformance::probe::load_probe_registry;
    use sync_conformance::scratch_folder::ScratchFolder;
    use sync_core::id::ReplicaId;
    use sync_core::json::Json;
    use sync_replica::call::{Call, Request};
    use sync_replica::decisions::seed_device::SeedDevice;
    use sync_replica::model::device::Device;
    use sync_replica::model::device_row::DeviceRow;
    use sync_replica::queries::device::DeviceQuery;
    use sync_replica::rounds::Rounds;
    use sync_replica::store::batch::StoreWrite;
    use sync_replica::store::entity::Stored;
    use sync_replica::store::key::{Handle, Table};
    use sync_replica::store::selection::KeySet;

    use super::*;
    use crate::file::StoreFile;

    // A seed of a device that holds one draft.
    fn seed(replica: &Replica, draft: &str) -> Call {
        let device = format!(
            r#"{{"active":"rp_00000000000000000000000000000001","replicas":[{{
                "meta":{{"replica":"rp_00000000000000000000000000000001","state":"anon","nextN":1,
                        "hlc":{{"ms":0,"counter":0}},"hlcHigh":"0:0:","admittedHigh":"0:0:",
                        "serverOffsetMs":0,"offsetSamples":[],"serverEpoch":null,"ackThrough":0,"authPaused":false}},
                "device":{{"probe":{{"draft":"{draft}"}}}}}}]}}"#
        );
        let device = Json::parse(device.as_bytes()).unwrap();
        let device = Device::decode(&device, replica.registry()).unwrap();
        Call::new(Request::SeedDevice(SeedDevice::new(device)))
    }

    #[test]
    fn each_connection_of_a_store_is_set_alike() {
        let folder = ScratchFolder::new("settings").unwrap();
        let file = StoreFile::new(&folder.new_store());
        let writer = file.open_writer().unwrap();
        let reader = file.open_reader().unwrap();

        let answers = "SELECT (SELECT timeout FROM pragma_busy_timeout), \
                       (SELECT journal_mode FROM pragma_journal_mode), \
                       (SELECT synchronous FROM pragma_synchronous), \
                       (SELECT foreign_keys FROM pragma_foreign_keys), \
                       (SELECT temp_store FROM pragma_temp_store), \
                       (SELECT secure_delete FROM pragma_secure_delete), \
                       (SELECT journal_size_limit FROM pragma_journal_size_limit)";
        let settings = [&writer.connection, &reader.connection].map(|connection| {
            let answers = connection.query_row(answers, [], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, i64>(4)?,
                    row.get::<_, i64>(5)?,
                    row.get::<_, i64>(6)?,
                ))
            });
            answers.unwrap()
        });

        let set = (5_000, "wal".to_string(), 2, 1, 2, 1, 4_194_304);
        assert_eq!(settings, [set.clone(), set]);
    }

    // A disk that is full in the middle of the writes, and a commit that fails after the last of them: nothing is answered, the store stands as it was, and the same connection goes on.
    #[test]
    fn a_turn_that_fails_leaves_the_store_as_it_was_and_the_next_one_runs() {
        let folder = ScratchFolder::new("failed_turns").unwrap();
        let replica = Replica::new(load_probe_registry().unwrap());
        let file = StoreFile::new(&folder.new_store());
        let mut writer = file.open_writer().unwrap();
        let mut reader = file.open_reader().unwrap();
        let mut device = || {
            let answer = reader.read(&replica, &Query::Device(DeviceQuery)).unwrap();
            answer.canonical()
        };
        let empty = device();
        let large = seed(&replica, &"draft ".repeat(100_000));

        writer.connection.pragma_update(None, "max_page_count", 20).unwrap();
        let turn = writer.turn(&replica).unwrap();
        let full = turn.decide(&large, &mut Rounds::new("seedDevice"));
        let after_full = device();

        writer.connection.pragma_update(None, "max_page_count", 1_000_000).unwrap();
        writer.connection.commit_hook(Some(|| true)).unwrap();
        let turn = writer.turn(&replica).unwrap();
        let uncommitted = turn.decide(&large, &mut Rounds::new("seedDevice"));
        let after_uncommitted = device();

        writer.connection.commit_hook(None::<fn() -> bool>).unwrap();
        let turn = writer.turn(&replica).unwrap();
        let mut rounds = Rounds::new("seedDevice");
        let decided = turn.decide(&large, &mut rounds).unwrap();
        let after_all = device();

        assert_eq!(full, Err(TurnError::File(FileFault::Full { code: 13 })));
        assert_eq!(
            uncommitted,
            Err(TurnError::File(FileFault::Failed { code: 531 }))
        );
        assert_eq!([&after_full, &after_uncommitted], [&empty, &empty]);
        assert_eq!((decided.writes().len(), rounds.count()), (3, 1));
        assert_ne!(after_all, empty);
    }

    #[test]
    fn a_turn_holds_the_one_write_and_a_reading_holds_one_state_of_the_store() {
        let folder = ScratchFolder::new("two_connections").unwrap();
        let replica = Replica::new(load_probe_registry().unwrap());
        let first_draft = seed(&replica, "First draft");
        let device = Query::Device(DeviceQuery);

        let file = StoreFile::new(&folder.new_store());
        let mut writer = file.open_writer().unwrap();
        let mut second_writer = file.open_writer().unwrap();
        let mut reader = file.open_reader().unwrap();
        writer.connection.busy_timeout(Duration::ZERO).unwrap();
        second_writer.connection.busy_timeout(Duration::ZERO).unwrap();

        let turn = writer.turn(&replica).unwrap();
        let second_turn = second_writer.turn(&replica).err();

        let reading = StorePort::new(reader.connection.transaction().unwrap());
        let reading = Turn::new(&replica, reading);
        let before = reading.read(&device).unwrap().canonical();
        turn.decide(&first_draft, &mut Rounds::new("seedDevice")).unwrap();
        let meanwhile = reading.read(&device).unwrap().canonical();
        let log_while_read = writer.empty_log();

        drop(reading);
        let after = reader.read(&replica, &device).unwrap().canonical();
        let log_after = writer.empty_log();

        assert_eq!(second_turn, Some(FileFault::Busy { code: 5 }));
        assert_eq!(meanwhile, before);
        assert_ne!(after, before);
        assert_eq!(log_while_read, Err(FileFault::Busy { code: 5 }));
        assert_eq!(log_after, Ok(()));
    }

    // What a person wrote, and a photo among it, is searched for in the bytes of the store's file and of its log.
    #[test]
    fn what_a_turn_removed_is_in_neither_file_once_the_log_is_emptied() {
        let folder = ScratchFolder::new("removed_words").unwrap();
        let path = folder.new_store();
        let mut writer = StoreFile::new(&path).open_writer().unwrap();
        let mut apply = |writes: &[StoreWrite]| {
            let port = writer.port().unwrap();
            port.apply(writes).unwrap();
            port.commit().unwrap();
        };

        let ours = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
        let others = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000002").unwrap());
        let row = |handle: &Handle, key: &str, value: String| {
            let row = DeviceRow::new(handle.clone(), "probe", key, Json::String(value.into()));
            StoreWrite::Put(row.stored().remove(0))
        };
        let found = |words: &str| {
            [path.clone(), path.with_extension("db-wal")].map(|file| {
                let bytes = fs::read(file).unwrap();
                bytes.windows(words.len()).filter(|window| *window == words.as_bytes()).count()
            })
        };

        let drafts = (0..200).map(|number| {
            let draft = format!("Dear diary {number}");
            row(&ours, &format!("draft {number}"), draft)
        });
        let mut written: Vec<StoreWrite> = drafts.collect();
        written.push(row(&ours, "photo", "Dear photo ".repeat(200_000)));
        written.push(row(&others, "note", "Another account's note".into()));
        apply(&written);
        // Two of them are written again, shorter and longer than they were, and then all of one replica's go.
        apply(&[row(&ours, "draft 1", "Dear".into())]);
        apply(&[row(&ours, "draft 2", "Dear diary ".repeat(1_000))]);
        apply(&[StoreWrite::Delete(KeySet::replica(Table::DeviceRow, &ours))]);
        let [_, diary_in_log] = found("Dear diary");
        let [_, photo_in_log] = found("Dear photo");

        writer.empty_log().unwrap();

        assert!(diary_in_log > 0 && photo_in_log > 0);
        assert_eq!(found("Dear diary"), [0, 0]);
        assert_eq!(found("Dear photo"), [0, 0]);
        assert_eq!(found("Another account's note"), [1, 0]);
    }

    #[test]
    fn the_log_a_large_body_swelled_is_cut_back_once_later_turns_begin_it_again() {
        let folder = ScratchFolder::new("log_size").unwrap();
        let path = folder.new_store();
        let mut writer = StoreFile::new(&path).open_writer().unwrap();
        let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
        let mut put = |value: String| {
            let value = Json::String(value.into());
            let row = DeviceRow::new(handle.clone(), "probe", "draft", value);
            let port = writer.port().unwrap();
            port.apply(&[StoreWrite::Put(row.stored().remove(0))]).unwrap();
            port.commit().unwrap();
        };
        let log_size = |path: &Path| fs::metadata(path.with_extension("db-wal")).unwrap().len();

        put("photo ".repeat(1_000_000));
        let with_a_photo = log_size(&path);
        put("First draft".into());
        put("Second draft".into());

        assert!(with_a_photo > 6_000_000);
        assert_eq!(log_size(&path), 4_194_304);
    }
}

use std::fs::OpenOptions;
use std::io;
use std::os::unix::fs::FileExt;

use rusqlite::config::DbConfig;
use rusqlite::{Connection, Transaction, TransactionBehavior, ffi};
use sync_replica::queries::typed_query::TypedQuery;
use sync_replica::replica::Replica;

use crate::errors::{FileFault, TurnError};
use crate::port::StorePort;
use crate::turn::Turn;

// The one connection that writes a file. There is none before the file's log is known to be on the disk, so what SQLite then moves from the log into the file, after a commit or as the last connection closes, is on the disk already.
pub struct Writer {
    connection: Connection,
}

impl Writer {
    // How much of the log is in memory at once while it is written again.
    const PIECE: usize = 256 * 1024;

    // Where a sync has failed the system may take what it did not write for written, and answer the next sync that all is well. The log then shows a turn that the next power cut takes, with every turn behind it. So its bytes are written over themselves, which harms none that is on the disk, and synced, before anything the file holds is told or moved.
    pub(crate) fn new(mut connection: Connection) -> Result<Self, FileFault> {
        // Whoever holds the file's one write keeps every other from adding to the log and from beginning it again.
        let immediate = TransactionBehavior::Immediate;
        let held = connection.transaction_with_behavior(immediate).map_err(FileFault::new)?;

        let met = |code: i32| move |error: io::Error| FileFault::at_log(&error, code);
        let log = format!("{}-wal", held.path().unwrap_or_default());
        let log = OpenOptions::new().read(true).write(true).open(log);
        let log = log.map_err(met(ffi::SQLITE_CANTOPEN))?;

        let mut piece = vec![0; Self::PIECE];
        let mut written = 0;
        loop {
            let read = log.read_at(&mut piece, written).map_err(met(ffi::SQLITE_IOERR_READ))?;
            if read == 0 {
                break;
            }
            log.write_all_at(&piece[..read], written).map_err(met(ffi::SQLITE_IOERR_WRITE))?;
            written += read as u64;
        }
        if written > 0 {
            log.sync_data().map_err(met(ffi::SQLITE_IOERR_FSYNC))?;
        }
        held.rollback().map_err(FileFault::new)?;

        let leaves_log = DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE;
        connection.set_db_config(leaves_log, false).map_err(FileFault::new)?;
        Ok(Self { connection })
    }

    // A turn that may decide, over a store.
    pub fn turn<'t>(&'t mut self, replica: &'t Replica) -> Result<Turn<'t>, FileFault> {
        let transaction = self.transaction()?;
        Ok(Turn::new(replica, StorePort::new(transaction)))
    }

    // A transaction that takes the file's one write as it begins, so nothing it reads is changed by another before it commits.
    pub(crate) fn transaction(&mut self) -> Result<Transaction<'_>, FileFault> {
        let immediate = TransactionBehavior::Immediate;
        self.connection.transaction_with_behavior(immediate).map_err(FileFault::new)
    }

    // Commits a transaction: the one place a turn's writes come to stand, and its failure the one that may not know whether they do. Nor is it known then what of the log is on the disk, so the connection leaves the log to the next opening.
    pub(crate) fn commit(transaction: Transaction<'_>) -> Result<(), FileFault> {
        let committed = transaction.execute_batch("COMMIT").map_err(FileFault::at_commit);

        if matches!(committed, Err(FileFault::Unsettled { .. })) {
            let leaves_log = DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE;
            transaction.set_db_config(leaves_log, true).map_err(FileFault::at_commit)?;
        }
        committed
    }

    // Moves the log into the file and leaves the log empty. Until then the log holds what earlier turns wrote, so a host asks for this once a turn has removed what must not stay on the device. It waits for each reader's turn to end, and is `Busy` where one outlasts the wait.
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

    // One state of a store, for as many questions as its caller has, whatever is written meanwhile.
    pub fn turn<'t>(&'t mut self, replica: &'t Replica) -> Result<Turn<'t>, FileFault> {
        let transaction = self.transaction()?;
        Ok(Turn::new(replica, StorePort::new(transaction)))
    }

    pub fn read<Q: TypedQuery>(
        &mut self,
        replica: &Replica,
        query: &Q,
    ) -> Result<Q::Answer, TurnError> {
        self.turn(replica).map_err(TurnError::File)?.read(query)
    }

    // A transaction that holds the state of the file as its first statement finds it.
    pub(crate) fn transaction(&mut self) -> Result<Transaction<'_>, FileFault> {
        self.connection.transaction().map_err(FileFault::new)
    }
}

// A test may watch a connection from the module of whoever holds it.
#[cfg(test)]
impl Writer {
    pub(crate) fn connection(&mut self) -> &mut Connection {
        &mut self.connection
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
    use sync_core::stamp::Actor;
    use sync_replica::call::{Call, Request};
    use sync_replica::clock::ClockReading;
    use sync_replica::decisions::commit::Commit;
    use sync_replica::decisions::seed_device::SeedDevice;
    use sync_replica::gestures::gesture::Gesture;
    use sync_replica::instance::actor::EngineActor;
    use sync_replica::instance::value::Instance;
    use sync_replica::model::device::Device;
    use sync_replica::model::device_row::DeviceRow;
    use sync_replica::model::replica_meta::Binding;
    use sync_replica::queries::device::DeviceQuery;
    use sync_replica::rounds::Rounds;
    use sync_replica::store::batch::StoreWrite;
    use sync_replica::store::entity::Stored;
    use sync_replica::store::key::{Handle, Table};
    use sync_replica::store::selection::KeySet;

    use super::*;
    use crate::entropy::{Entropy, SystemEntropy};
    use crate::file::StoreFile;
    use crate::killing::{DoomedWrite, KilledWrites};

    // A seed of a device that holds one draft.
    fn seed(replica: &Replica, draft: &str) -> Call {
        let device = format!(
            r#"{{"active":"rp_00000000000000000000000000000001","replicas":[{{
                "meta":{{"replica":"rp_00000000000000000000000000000001","state":"anon","nextN":1,
                        "hlc":{{"ms":0,"counter":0}},"hlcHigh":"0:0:","admittedHigh":"0:0:",
                        "serverOffsetMs":0,"offsetSamples":[],"serverEpoch":null,"ackThrough":0,"authPaused":false}},
                "device":{{"probe":{{"draft":"{draft}","picture:photo0001":"First photo","rack":100}}}}}}]}}"#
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
            let answer = reader.read(&replica, &DeviceQuery::Stored).unwrap();
            answer.canonical()
        };
        let empty = device();
        let large = || seed(&replica, &"draft ".repeat(100_000));

        writer.connection.pragma_update(None, "max_page_count", 20).unwrap();
        let turn = writer.turn(&replica).unwrap();
        let full = turn.decide(large(), &SystemEntropy, &mut Rounds::new("seedDevice"));
        let after_full = device();

        writer.connection.pragma_update(None, "max_page_count", 1_000_000).unwrap();
        writer.connection.commit_hook(Some(|| true)).unwrap();
        let turn = writer.turn(&replica).unwrap();
        let uncommitted = turn.decide(large(), &SystemEntropy, &mut Rounds::new("seedDevice"));
        let after_uncommitted = device();

        writer.connection.commit_hook(None::<fn() -> bool>).unwrap();
        let turn = writer.turn(&replica).unwrap();
        let mut rounds = Rounds::new("seedDevice");
        let decided = turn.decide(large(), &SystemEntropy, &mut rounds).unwrap();
        let after_all = device();

        assert_eq!(full, Err(TurnError::File(FileFault::Full { code: 13 })));
        assert_eq!(
            uncommitted,
            Err(TurnError::File(FileFault::Unsettled { code: 531 }))
        );
        assert_eq!([&after_full, &after_uncommitted], [&empty, &empty]);
        assert_eq!((decided.writes().len(), rounds.count()), (5, 1));
        assert_ne!(after_all, empty);
    }

    #[test]
    fn a_turn_holds_the_one_write_and_a_reading_holds_one_state_of_the_store() {
        let folder = ScratchFolder::new("two_connections").unwrap();
        let replica = Replica::new(load_probe_registry().unwrap());
        let first_draft = seed(&replica, "First draft");
        let device = DeviceQuery::Stored;

        let file = StoreFile::new(&folder.new_store());
        let mut writer = file.open_writer().unwrap();
        let mut second_writer = file.open_writer().unwrap();
        let mut reader = file.open_reader().unwrap();
        writer.connection.busy_timeout(Duration::ZERO).unwrap();
        second_writer.connection.busy_timeout(Duration::ZERO).unwrap();

        let turn = writer.turn(&replica).unwrap();
        let second_turn = second_writer.turn(&replica).err();

        let reading = StorePort::new(reader.transaction().unwrap());
        let reading = Turn::new(&replica, reading);
        let before = reading.read(&device).unwrap().canonical();
        turn.decide(first_draft, &SystemEntropy, &mut Rounds::new("seedDevice")).unwrap();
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
        let registry = load_probe_registry().unwrap();
        let folder = ScratchFolder::new("removed_words").unwrap();
        let path = folder.new_store();
        let mut writer = StoreFile::new(&path).open_writer().unwrap();
        let mut apply = |writes: &[StoreWrite]| {
            let port = StorePort::new(writer.transaction().unwrap());
            port.apply(writes).unwrap();
            port.commit().unwrap();
        };

        let ours = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
        let others = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000002").unwrap());
        let row = |handle: &Handle, key: &str, value: String| {
            let value = Json::String(value.into());
            let row = DeviceRow::new(handle.clone(), &registry, "probe", key, value);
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
        let registry = load_probe_registry().unwrap();
        let folder = ScratchFolder::new("log_size").unwrap();
        let path = folder.new_store();
        let mut writer = StoreFile::new(&path).open_writer().unwrap();
        let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
        let mut put = |value: String| {
            let value = Json::String(value.into());
            let row = DeviceRow::new(handle.clone(), &registry, "probe", "draft", value);
            let port = StorePort::new(writer.transaction().unwrap());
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

    // The bytes 0, 1, 2 and on at each draw, so a gesture is written alike in any process.
    struct SameBytes;

    impl Entropy for SameBytes {
        fn draw(&self, count: usize) -> Option<Vec<u8>> {
            Some((0..=u8::MAX).cycle().take(count).collect())
        }
    }

    // A gesture that adds two cards, writes a photo of 6 MB over another and deletes a device row. The photo is more than SQLite holds in memory, so its pages are in the log before the turn commits.
    fn photo_gesture(replica: &Replica) -> Call {
        let photo = "photo ".repeat(1_000_000);
        let gesture = format!(
            r#"{{"scope":"self/probe","changes":[
                    {{"op":"create","t":"card","id":"card0001","f":{{"title":"Big task"}}}},
                    {{"op":"create","t":"card","id":"card0002","f":{{"title":"Small task"}}}}],
                "opts":{{"local":{{"picture:photo0001":"{photo}","rack":null}}}}}}"#
        );
        let gesture = Json::parse(gesture.as_bytes()).unwrap();
        let gesture = Gesture::decode(
            replica.registry(),
            gesture.get("scope"),
            gesture.get("changes"),
            gesture.get("opts"),
        );

        let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
        let commit = Commit::new(
            Some(Binding::new(handle, None)),
            gesture.unwrap(),
            Instance::new(EngineActor::new(Actor::new("r_aaaaaaaaaaaa").unwrap()).unwrap()),
            ClockReading::new(5000, 1000, "first boot"),
            None,
            Vec::new(),
        );
        Call::new(Request::Commit(Box::new(commit)))
    }

    #[test]
    #[ignore = "it stops in the middle of a turn until it is killed: the test below runs it, in processes of its own"]
    fn a_turn_that_waits_to_be_killed() {
        let doomed = DoomedWrite::new();
        let replica = Replica::new(load_probe_registry().unwrap());
        let mut writer = StoreFile::new(doomed.store()).open_writer().unwrap();

        doomed.count(&mut writer.connection);
        let turn = writer.turn(&replica).unwrap();
        turn.decide(
            photo_gesture(&replica),
            &SameBytes,
            &mut Rounds::new("commit"),
        )
        .unwrap();
        DoomedWrite::wait();
    }

    // Killed as each statement of the turn is about to run, the commit the last of them, and once more after it.
    #[test]
    fn a_process_killed_at_any_statement_of_a_turn_leaves_the_store_before_it_or_after_it_whole() {
        let folder = ScratchFolder::new("killed").unwrap();
        let replica = Replica::new(load_probe_registry().unwrap());
        let bodies = |path: &Path| {
            let store = Connection::open(path).unwrap();
            let sound: String =
                store.query_row("PRAGMA integrity_check", [], |row| row.get(0)).unwrap();
            assert_eq!(sound, "ok");
            assert!(!store.prepare("PRAGMA foreign_key_check").unwrap().exists([]).unwrap());

            let bodies = "SELECT place, value, (SELECT group_concat(hex(place) ORDER BY place) \
                                               FROM search WHERE body = body.id) \
                          FROM body ORDER BY place";
            let mut bodies = store.prepare(bodies).unwrap();
            let bodies = bodies.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)));
            let bodies: Vec<(Vec<u8>, Vec<u8>, Option<String>)> =
                bodies.unwrap().map(Result::unwrap).collect();
            bodies
        };

        let seeded = folder.new_store();
        let mut writer = StoreFile::new(&seeded).open_writer().unwrap();
        let turn = writer.turn(&replica).unwrap();
        turn.decide(
            seed(&replica, "First draft"),
            &SameBytes,
            &mut Rounds::new("seedDevice"),
        )
        .unwrap();
        drop(writer);
        let before = bodies(&seeded);

        let whole = folder.new_store();
        fs::copy(&seeded, &whole).unwrap();
        let mut writer = StoreFile::new(&whole).open_writer().unwrap();
        let statements = KilledWrites::watch_statements(&mut writer.connection);
        let turn = writer.turn(&replica).unwrap();
        turn.decide(
            photo_gesture(&replica),
            &SameBytes,
            &mut Rounds::new("commit"),
        )
        .unwrap();
        drop(writer);
        let after = bodies(&whole);

        let waiting = "connections::tests::a_turn_that_waits_to_be_killed";
        let killed = KilledWrites::new(statements, waiting, &seeded, &folder);
        let stood = killed.stores().iter().map(|(store, _)| {
            let stands = bodies(store);
            (stands == before, stands == after)
        });
        let stood: Vec<(bool, bool)> = stood.collect();

        let turn_length = killed.statements().len();
        let mut expected = vec![(true, false); turn_length];
        expected.push((false, true));
        assert_eq!(stood, expected);

        // The turn killed at its commit had left most of the photo in the log, and none of that is the store's. The next process writes the same gesture whole.
        let (killed_at_commit, log) = &killed.stores()[turn_length - 1];
        assert_eq!(killed.statements().last().unwrap(), "COMMIT");
        assert!(*log > 4_000_000);
        let mut writer = StoreFile::new(killed_at_commit).open_writer().unwrap();
        let turn = writer.turn(&replica).unwrap();
        turn.decide(
            photo_gesture(&replica),
            &SameBytes,
            &mut Rounds::new("commit"),
        )
        .unwrap();
        assert!(bodies(killed_at_commit) == after);
    }
}

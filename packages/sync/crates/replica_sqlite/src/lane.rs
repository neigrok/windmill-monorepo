use std::sync::{Mutex, MutexGuard, PoisonError, RwLock};

use crate::connections::{Reader, Writer};
use crate::errors::{CallError, Ending, FileFault, OpenError, Stop};
use crate::file::DatabaseFile;

// The one way to a file, from any thread: a call that may write waits for the turn before it, a reading waits for none, and in which order the turns come is for whoever calls to say.
pub(crate) struct Lane {
    file: DatabaseFile,
    // The connections that read, each while no reading uses it. They stand before the one that writes and so are closed before it: SQLite puts the log away as the last connection closes, if that one is a writer that knows the log to be on the disk.
    idle_readers: Mutex<Vec<Reader>>,
    // The one connection that writes. A turn takes it out and puts it back once it has ended, so one that panics closes it, and the next opens the file again.
    idle_writer: Mutex<Option<Writer>>,
    // Held by each reading while it lasts, so that a turn can wait for all of them to end.
    readings: RwLock<()>,
    standing: Mutex<Standing>,
}

// What the calls before leave for the next. It is locked for a moment and never through a call.
struct Standing {
    // Whether the last turn panicked.
    panicked: bool,
    stopped: Option<Stop>,
}

impl Lane {
    // More readings may run at once, each on its own connection, and no more connections than these are kept for the next.
    const IDLE_READERS: usize = 3;

    // Opens the file, or makes it where it holds nothing.
    pub fn new(file: DatabaseFile) -> Result<Self, OpenError> {
        let writer = file.open_writer()?;

        Ok(Self {
            file,
            idle_readers: Mutex::new(Vec::new()),
            idle_writer: Mutex::new(Some(writer)),
            readings: RwLock::new(()),
            standing: Mutex::new(Standing {
                panicked: false,
                stopped: None,
            }),
        })
    }

    // One turn: every call that may write passes here, one at a time, and what it does outside the file while its turn lasts is done one at a time too.
    pub fn write<Answered, Failure: Ending>(
        &self,
        work: impl FnOnce(&mut Writer) -> Result<Answered, Failure>,
    ) -> Result<Answered, CallError<Failure>> {
        let mut idle = self.idle_writer.lock().unwrap_or_else(PoisonError::into_inner);
        self.go_on().map_err(CallError::Stopped)?;

        let mut writer = match idle.take() {
            Some(writer) => writer,
            None => {
                let opened = self.file.reopen_writer().inspect_err(|error| self.heed(error));
                opened.map_err(CallError::Open)?
            }
        };

        let answered = work(&mut writer);
        self.standing().panicked = false;

        let Some(stop) = answered.as_ref().err().and_then(Failure::stop) else {
            *idle = Some(writer);
            return answered.map_err(CallError::Failed);
        };
        self.close(writer, &stop);

        answered.map_err(|failure| match stop {
            Stop::Unsettled(fault) => CallError::Unsettled(fault),
            Stop::Damaged(_) | Stop::Corrupt(_) | Stop::Panicked => CallError::Failed(failure),
        })
    }

    // One reading, over the file as the last turn before it left it. It waits for no turn but one that closes the file.
    pub fn read<Answered, Failure: Ending>(
        &self,
        work: impl FnOnce(&mut Reader) -> Result<Answered, Failure>,
    ) -> Result<Answered, CallError<Failure>> {
        let _reading = self.readings.read().unwrap_or_else(PoisonError::into_inner);
        self.go_on().map_err(CallError::Stopped)?;

        // Taken out while it reads, so a reading that panics closes its connection and no other's.
        let idle = self.idle_readers().pop();
        let mut reader = match idle {
            Some(reader) => reader,
            None => {
                let opened = self.file.open_reader().inspect_err(|error| self.heed(error));
                opened.map_err(CallError::Open)?
            }
        };

        let answered = work(&mut reader);
        let mut idle = self.idle_readers();
        if idle.len() < Self::IDLE_READERS {
            idle.push(reader);
        }
        drop(idle);

        answered.inspect_err(|failure| self.heed(failure)).map_err(CallError::Failed)
    }

    // Leaves nothing in the file's log of what the turns before removed, which whoever removed what must not stay on the phone asks for (`Writer::empty_log`).
    pub fn empty_log(&self) -> Result<(), CallError<FileFault>> {
        self.write(Writer::empty_log)
    }

    pub fn is_stopped(&self) -> bool {
        self.standing().stopped.is_some()
    }

    // Whether a call may begin, or what stopped them. A turn that panicked left the writer's lock poisoned, and the first call to come after it counts it.
    fn go_on(&self) -> Result<(), Stop> {
        let mut standing = self.standing();

        if self.idle_writer.is_poisoned() {
            self.idle_writer.clear_poison();
            if standing.panicked {
                standing.stopped.get_or_insert(Stop::Panicked);
            }
            standing.panicked = true;
        }

        match &standing.stopped {
            Some(stop) => Err(stop.clone()),
            None => Ok(()),
        }
    }

    // Stops the calls after a turn and closes every connection, once each reading that runs has ended. As long as one is open the next opening is told of the log by those before it, who do not know of a commit that failed. Only the first to open the file reads the log itself, as the first after the process has died does.
    fn close(&self, writer: Writer, stop: &Stop) {
        let _no_reading = self.readings.write().unwrap_or_else(PoisonError::into_inner);

        self.idle_readers().clear();
        drop(writer);
        self.standing().stopped.get_or_insert(stop.clone());
    }

    // Stops the calls after this one where it ended in what stops them.
    fn heed(&self, ending: &impl Ending) {
        if let Some(stop) = ending.stop() {
            self.standing().stopped.get_or_insert(stop);
        }
    }

    // Nothing that can fail runs under this lock or the readers', so a poisoned one holds what it held.
    fn standing(&self) -> MutexGuard<'_, Standing> {
        self.standing.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn idle_readers(&self) -> MutexGuard<'_, Vec<Reader>> {
        self.idle_readers.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

// A test may ask from the module of whoever holds a lane whether a turn runs in it.
#[cfg(test)]
impl Lane {
    pub fn runs_a_turn(&self) -> bool {
        self.idle_writer.try_lock().is_err()
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::process::ExitStatusExt;
    use std::panic::{self, AssertUnwindSafe};
    use std::path::Path;
    use std::sync::Barrier;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::thread;
    use std::time::Duration;

    use sync_conformance::scratch_folder::ScratchFolder;

    use super::*;
    use crate::failing::FailingDisk;
    use crate::file::FileKind;
    use crate::killing::DoomedWrite;

    // A lane to a file of words.
    fn lane(path: &Path) -> Lane {
        open(path).unwrap()
    }

    fn open(path: &Path) -> Result<Lane, OpenError> {
        let words = "CREATE TABLE IF NOT EXISTS word (word TEXT NOT NULL) STRICT;";
        Lane::new(DatabaseFile::new(path, FileKind::new(*b"word", 1, words)))
    }

    // One turn that writes a word.
    fn write(lane: &Lane, word: &str) -> Result<(), CallError<FileFault>> {
        lane.write(|writer| {
            let transaction = writer.transaction()?;
            let written = transaction.execute("INSERT INTO word VALUES (?1)", [word]);
            written.map_err(FileFault::new)?;
            Writer::commit(transaction)
        })
    }

    // One reading of every word.
    fn read(lane: &Lane) -> Result<String, CallError<FileFault>> {
        lane.read(|reader| {
            let transaction = reader.transaction()?;
            let words = "SELECT coalesce(group_concat(word, ' ' ORDER BY word), '') FROM word";
            transaction.query_row(words, [], |row| row.get(0)).map_err(FileFault::new)
        })
    }

    // A turn that panics once its word is written and not yet committed. The panic is caught where a phone's one entry catches it, above the lane.
    fn panic_in_a_turn(lane: &Lane) {
        let panicked = panic::catch_unwind(AssertUnwindSafe(|| {
            lane.write::<(), FileFault>(|writer| {
                let transaction = writer.transaction()?;
                transaction.execute("INSERT INTO word VALUES ('lost')", []).unwrap();
                panic!("Dear diary");
            })
        }));
        assert!(panicked.is_err());
    }

    #[test]
    fn while_a_turn_runs_no_other_begins_and_readings_wait_for_none() {
        let folder = ScratchFolder::new("held_turn").unwrap();
        let lane = lane(&folder.new_store());
        let meeting = Barrier::new(2);

        thread::scope(|scope| {
            let turn = scope.spawn(|| {
                lane.write::<(), FileFault>(|_| {
                    meeting.wait();
                    meeting.wait();
                    Ok(())
                })
            });
            meeting.wait();
            let turn_runs = lane.runs_a_turn();
            let readings = [(); 5].map(|()| read(&lane));
            meeting.wait();

            assert_eq!(turn.join().unwrap(), Ok(()));
            assert!(turn_runs);
            assert_eq!(readings, [(); 5].map(|()| Ok(String::new())));
        });
        let kept_of_one_at_a_time = lane.idle_readers().len();

        let as_after_many_at_once = [(); 5].map(|()| lane.file.open_reader().unwrap());
        lane.idle_readers().extend(as_after_many_at_once);
        for _ in 0..5 {
            read(&lane).unwrap();
        }

        assert_eq!(kept_of_one_at_a_time, 1);
        assert_eq!(lane.idle_readers().len(), 3);
    }

    #[test]
    fn a_turn_that_panicked_leaves_nothing_and_two_in_a_row_stop_the_calls() {
        let folder = ScratchFolder::new("panicked_turns").unwrap();
        let path = folder.new_store();
        let lane = lane(&path);
        let has_a_writer =
            || lane.idle_writer.lock().unwrap_or_else(PoisonError::into_inner).is_some();

        panic_in_a_turn(&lane);
        let closed = !has_a_writer();
        write(&lane, "first").unwrap();
        assert!(closed && has_a_writer());

        // A turn that ended without an answer ended all the same, so the panic after it is the first again.
        panic_in_a_turn(&lane);
        let busy = FileFault::Busy { code: 5 };
        let ended = lane.write::<(), FileFault>(|_| Err(busy.clone()));
        panic_in_a_turn(&lane);
        assert_eq!(ended, Err(CallError::Failed(busy)));
        assert_eq!(read(&lane), Ok("first".into()));

        // The reading between the two does not part them.
        panic_in_a_turn(&lane);
        let stopped = CallError::Stopped(Stop::Panicked);
        assert_eq!(read(&lane), Err(stopped.clone()));
        assert_eq!(write(&lane, "second"), Err(stopped.clone()));
        assert_eq!(lane.empty_log(), Err(stopped));

        // Nothing is wrong with the file: the next lane to it goes on.
        let next = super::tests::lane(&path);
        assert_eq!(write(&next, "second"), Ok(()));
        assert_eq!(read(&next), Ok("first second".into()));
    }

    #[test]
    fn a_reading_that_panicked_closes_its_own_connection_and_counts_for_nothing() {
        let folder = ScratchFolder::new("panicked_readings").unwrap();
        let lane = lane(&folder.new_store());
        write(&lane, "first").unwrap();
        read(&lane).unwrap();

        let kept = [(); 3].map(|()| {
            let panicked = panic::catch_unwind(AssertUnwindSafe(|| {
                lane.read::<(), FileFault>(|_| panic!("Dear diary"))
            }));
            assert!(panicked.is_err());
            lane.idle_readers().len()
        });

        assert_eq!(kept, [0, 0, 0]);
        assert_eq!(read(&lane), Ok("first".into()));
        assert_eq!(write(&lane, "second"), Ok(()));
    }

    // The pages after the first are written over, which the opening does not read, or the whole file, which a turn finds when it opens it again.
    #[test]
    fn a_damaged_file_stops_the_calls_whether_a_turn_met_it_a_reading_or_an_opening() {
        let folder = ScratchFolder::new("damaged_files").unwrap();
        let written = || {
            let path = folder.new_store();
            write(&lane(&path), "first").unwrap();
            path
        };
        let damaged = || {
            let path = written();
            let mut bytes = fs::read(&path).unwrap();
            bytes[4096..].fill(0xaa);
            fs::write(&path, bytes).unwrap();
            lane(&path)
        };
        let damage = FileFault::Damaged { code: 11 };
        let stopped = CallError::Stopped(Stop::Damaged(damage.clone()));

        let by_a_turn = damaged();
        assert_eq!(
            write(&by_a_turn, "second"),
            Err(CallError::Failed(damage.clone()))
        );
        assert_eq!(read(&by_a_turn), Err(stopped.clone()));
        assert_eq!(write(&by_a_turn, "second"), Err(stopped.clone()));

        let by_a_reading = damaged();
        assert_eq!(read(&by_a_reading), Err(CallError::Failed(damage)));
        assert_eq!(write(&by_a_reading, "second"), Err(stopped));

        let no_database = FileFault::Damaged { code: 26 };
        let unopened = CallError::Open(OpenError::File(no_database.clone()));
        let stopped = CallError::Stopped(Stop::Damaged(no_database));
        let written_over = |path: &Path| fs::write(path, b"Dear diary, ".repeat(1_000)).unwrap();

        let path = written();
        let by_a_writer = lane(&path);
        panic_in_a_turn(&by_a_writer);
        written_over(&path);
        assert_eq!(write(&by_a_writer, "second"), Err(unopened.clone()));
        assert_eq!(read(&by_a_writer), Err(stopped.clone()));

        let path = written();
        let by_a_reader = lane(&path);
        written_over(&path);
        assert_eq!(read(&by_a_reader), Err(unopened));
        assert_eq!(write(&by_a_reader, "second"), Err(stopped.clone()));
        assert_eq!(
            stopped.to_string(),
            "no call is taken any more: the file is damaged (SQLite's 26)"
        );
    }

    // Beside a turn, and beside another reading, that ends after it in damage of its own.
    #[test]
    fn of_two_calls_that_met_what_stops_the_first_is_the_one_told_after() {
        let folder = ScratchFolder::new("met_twice").unwrap();
        let first = FileFault::Damaged { code: 11 };
        let second = FileFault::Damaged { code: 26 };
        let meets_first = |lane: &Lane| lane.read::<(), FileFault>(|_| Err(first.clone()));

        let beside_a_turn = lane(&folder.new_store());
        let turn = beside_a_turn.write::<(), FileFault>(|_| {
            meets_first(&beside_a_turn).unwrap_err();
            Err(second.clone())
        });
        let beside_a_reading = lane(&folder.new_store());
        let reading = beside_a_reading.read::<(), FileFault>(|_| {
            meets_first(&beside_a_reading).unwrap_err();
            Err(second.clone())
        });

        assert_eq!(
            [turn, reading],
            [(); 2].map(|()| Err(CallError::Failed(second.clone())))
        );
        let later = [read(&beside_a_turn), read(&beside_a_reading)];
        let stopped = CallError::Stopped(Stop::Damaged(first.clone()));
        assert_eq!(later, [Err(stopped.clone()), Err(stopped)]);
    }

    #[test]
    fn a_file_that_is_full_or_busy_or_does_not_open_stops_no_call_after() {
        let folder = ScratchFolder::new("passing_faults").unwrap();
        let path = folder.new_store();
        let lane = lane(&path);
        let faults = [
            FileFault::Full { code: 13 },
            FileFault::Busy { code: 5 },
            FileFault::Failed { code: 1034 },
        ];
        for fault in faults {
            let turn = lane.write::<(), FileFault>(|_| Err(fault.clone()));
            let reading = lane.read::<(), FileFault>(|_| Err(fault.clone()));
            assert_eq!(
                [turn, reading],
                [(); 2].map(|()| Err(CallError::Failed(fault.clone())))
            );
        }
        assert_eq!(lane.idle_readers().len(), 1);

        // While a folder stands where the file was, no turn can open it.
        panic_in_a_turn(&lane);
        let aside = folder.new_store();
        fs::rename(&path, &aside).unwrap();
        fs::create_dir(&path).unwrap();
        let unopened = write(&lane, "first");
        fs::remove_dir(&path).unwrap();
        fs::rename(&aside, &path).unwrap();

        let cannot_open = OpenError::File(FileFault::Failed { code: 14 });
        assert_eq!(unopened, Err(CallError::Open(cannot_open)));
        assert_eq!(write(&lane, "first"), Ok(()));
        assert_eq!(read(&lane), Ok("first".into()));
    }

    #[test]
    fn a_lane_that_is_dropped_leaves_no_log_behind() {
        let folder = ScratchFolder::new("dropped").unwrap();
        let path = folder.new_store();
        let lane = lane(&path);
        write(&lane, "first").unwrap();
        read(&lane).unwrap();

        let log = path.with_extension("db-wal");
        let stood = log.exists();
        drop(lane);

        assert_eq!([stood, log.exists()], [true, false]);
    }

    // Whoever deletes a file closes its lane first. Where nobody did, no empty file takes its place.
    #[test]
    fn a_file_that_is_gone_or_emptied_is_not_made_again_by_a_lane_that_had_it() {
        let folder = ScratchFolder::new("gone").unwrap();
        let path = folder.new_store();
        let lane = lane(&path);
        write(&lane, "first").unwrap();

        for file in [
            path.clone(),
            path.with_extension("db-wal"),
            path.with_extension("db-shm"),
        ] {
            fs::remove_file(file).unwrap();
        }
        panic_in_a_turn(&lane);
        let gone = [write(&lane, "second"), read(&lane).map(drop)];
        let made = path.exists();
        fs::write(&path, "").unwrap();
        let emptied = [write(&lane, "second"), read(&lane).map(drop)];

        let cannot_open = CallError::Open(OpenError::File(FileFault::Failed { code: 14 }));
        assert_eq!(gone, [Err(cannot_open.clone()), Err(cannot_open)]);
        assert!(!made);
        assert_eq!(
            emptied,
            [(); 2].map(|()| Err(CallError::Open(OpenError::Unmade)))
        );
        assert_eq!(fs::metadata(&path).unwrap().len(), 0);
    }

    // An opening writes the log again as nobody else writes it.
    #[test]
    fn an_opening_waits_for_the_turn_that_runs() {
        let folder = ScratchFolder::new("opening_beside").unwrap();
        let path = folder.new_store();
        let first = lane(&path);
        let begun = Barrier::new(2);
        let ended = AtomicBool::new(false);

        let turn_had_ended = thread::scope(|scope| {
            scope.spawn(|| {
                let turn = first.write::<(), FileFault>(|writer| {
                    let transaction = writer.transaction()?;
                    begun.wait();
                    thread::sleep(Duration::from_millis(50));
                    ended.store(true, Ordering::Relaxed);
                    Writer::commit(transaction)
                });
                turn.unwrap();
            });
            begun.wait();
            lane(&path);
            ended.load(Ordering::Relaxed)
        });

        assert!(turn_had_ended);
    }

    // Every way a disk without room can cut a turn of several pages, a few hundred bytes further each time, the last page with its mark among them.
    #[test]
    #[ignore = "its disk fails: a test below runs it, in a process of its own"]
    fn turns_that_find_no_room_at_their_commit() {
        let folder = ScratchFolder::new("no_room").unwrap();
        let path = folder.new_store();
        let disk = FailingDisk::new(&path);
        let lane = lane(&path);
        write(&lane, "first").unwrap();
        let several_pages = "second".repeat(2_000);
        let first_turn = disk.log_size();

        let mut cuts = 0;
        for end in (first_turn..).step_by(500) {
            disk.end_log_at(end);
            let ended = write(&lane, &several_pages);
            if ended.is_ok() {
                break;
            }
            let after_a_death = super::tests::lane(&disk.as_after_a_death(&folder));

            assert_eq!(ended, Err(CallError::Failed(FileFault::Full { code: 13 })));
            assert_eq!(
                [read(&lane), read(&after_a_death)],
                [Ok("first".into()), Ok("first".into())]
            );
            cuts += 1;
        }

        let second_turn = disk.log_size() - first_turn;
        assert!(second_turn > 4 * 4_096);
        assert_eq!(cuts, second_turn.div_ceil(500));
        assert_eq!(read(&lane), Ok(format!("first {several_pages}")));
    }

    #[test]
    fn a_commit_that_finds_no_room_is_not_written_and_stops_nothing() {
        let folder = ScratchFolder::new("runs_no_room").unwrap();
        FailingDisk::run(
            "lane::tests::turns_that_find_no_room_at_their_commit",
            &folder,
        );
    }

    #[test]
    #[ignore = "its disk fails: a test below runs it, in a process of its own"]
    fn an_emptying_of_the_log_that_is_not_synced() {
        let folder = ScratchFolder::new("unsynced_emptying").unwrap();
        let path = folder.new_store();
        let disk = FailingDisk::new(&path);
        let lane = lane(&path);
        write(&lane, "first").unwrap();

        disk.fail_syncs();
        let failed = lane.empty_log();
        let left = disk.log_size();
        disk.mend();
        let emptied = lane.empty_log();

        assert_eq!(
            failed,
            Err(CallError::Failed(FileFault::Failed { code: 1034 }))
        );
        assert!(left > 0);
        assert_eq!((emptied, disk.log_size()), (Ok(()), 0));
    }

    #[test]
    fn an_emptying_that_failed_is_said_to_have_failed_and_stops_nothing() {
        let folder = ScratchFolder::new("runs_unsynced_emptying").unwrap();
        FailingDisk::run(
            "lane::tests::an_emptying_of_the_log_that_is_not_synced",
            &folder,
        );
    }

    // The lane that stopped is kept beside the next one, as a host may do. It leaves the log, which holds the turn whole, so the turn stands: after a death, and after a cut of the power once an opening has shown it.
    #[test]
    #[ignore = "its disk fails: a test below runs it, in a process of its own"]
    fn turns_whose_commit_is_not_synced() {
        let folder = ScratchFolder::new("unsynced").unwrap();
        let once: fn(&FailingDisk) = FailingDisk::fail_next_sync;
        let always: fn(&FailingDisk) = FailingDisk::fail_syncs;

        for fail in [once, always] {
            let path = folder.new_store();
            let disk = FailingDisk::new(&path);
            disk.keep_apart_what_reaches_it();
            let stopped = lane(&path);
            write(&stopped, "first").unwrap();
            read(&stopped).unwrap();

            fail(&disk);
            let met = write(&stopped, "second");
            let later = [
                write(&stopped, "third"),
                read(&stopped).map(drop),
                stopped.empty_log(),
            ];
            disk.mend();
            let cut_before = read(&lane(&disk.as_after_a_cut(&folder)));

            let next = lane(&path);
            let shown = read(&next);
            let after_a_death = read(&lane(&disk.as_after_a_death(&folder)));
            let after_a_cut = read(&lane(&disk.as_after_a_cut(&folder)));

            let fault = FileFault::Unsettled { code: 1034 };
            assert_eq!(met, Err(CallError::Unsettled(fault.clone())));
            assert_eq!(
                later,
                [(); 3].map(|()| Err(CallError::Stopped(Stop::Unsettled(fault.clone()))))
            );
            assert_eq!(cut_before, Ok("first".into()));
            assert_eq!(
                [shown, after_a_death, after_a_cut],
                [(); 3].map(|()| Ok("first second".into()))
            );
        }
    }

    // Two openings after a turn that was not synced: one finds no room to write the log again, and the sync of the other fails. The disk then answers every further sync that all is well, and the power goes once the store has taken three pages. The turn has many more, and none of them may stand without the rest.
    #[test]
    #[ignore = "its disk fails: a test below runs it, in a process of its own"]
    fn an_opening_whose_log_is_not_synced() {
        let folder = ScratchFolder::new("unsynced_opening").unwrap();
        let path = folder.new_store();
        let before = lane(&path);
        for _ in 0..50 {
            write(&before, &"small ".repeat(2_000)).unwrap();
        }
        drop(before);
        // How often each text stands in the file, and how sound SQLite finds it.
        let stand = |lane: &Lane| {
            lane.read::<(i64, i64, String), FileFault>(|reader| {
                let reading = reader.transaction()?;
                let count = |text: &str| {
                    let count =
                        "SELECT sum(length(word) - length(replace(word, ?1, ''))) / 5 FROM word";
                    reading.query_row(count, [text], |row| row.get(0)).unwrap()
                };
                let sound = reading.query_row("PRAGMA integrity_check", [], |row| row.get(0));
                Ok((count("small"), count("large"), sound.unwrap()))
            })
        };

        let disk = FailingDisk::new(&path);
        disk.keep_apart_what_reaches_it();
        let stopped = lane(&path);
        write(&stopped, "small").unwrap();
        let answered = disk.log_size();
        disk.fail_next_sync();
        let met = stopped.write(|writer| {
            let transaction = writer.transaction()?;
            let larger = "UPDATE word SET word = replace(word, 'small', 'large')";
            transaction.execute(larger, []).unwrap();
            Writer::commit(transaction)
        });
        let turn = disk.log_size() - answered;

        disk.end_the_stores_writes_after(3);
        disk.end_log_at(answered);
        let without_room = open(&path).map(drop);
        disk.mend();
        disk.end_the_stores_writes_after(3);
        disk.fail_next_sync();
        let not_synced = open(&path).map(drop);
        let after_a_cut = stand(&lane(&disk.as_after_a_cut(&folder)));
        disk.mend();
        let next = lane(&path);
        write(&next, "small").unwrap();
        let shown = stand(&next);
        let after_the_next = stand(&lane(&disk.as_after_a_cut(&folder)));

        let unsettled = FileFault::Unsettled { code: 1034 };
        assert_eq!(met, Err(CallError::Unsettled(unsettled)));
        assert!(turn > 500_000);
        let faults = [
            FileFault::Full { code: 13 },
            FileFault::Failed { code: 1034 },
        ];
        assert_eq!(
            [without_room, not_synced],
            faults.map(|fault| Err(OpenError::File(fault)))
        );
        assert_eq!(after_a_cut, Ok((100_001, 0, "ok".into())));
        assert_eq!(
            [shown, after_the_next],
            [(); 2].map(|()| Ok((1, 100_001, "ok".into())))
        );
    }

    #[test]
    fn an_opening_that_cannot_sync_the_log_opens_nothing_and_leaves_no_turn_by_half() {
        let folder = ScratchFolder::new("runs_unsynced_opening").unwrap();
        FailingDisk::run("lane::tests::an_opening_whose_log_is_not_synced", &folder);
    }

    #[test]
    #[ignore = "it is killed where it would sync its turn: the test below runs it, in a process of its own"]
    fn a_turn_that_is_killed_at_its_sync() {
        let doomed = DoomedWrite::new();
        let lane = lane(doomed.store());
        write(&lane, "first").unwrap();

        FailingDisk::new(doomed.store()).kill_at_the_next_sync();
        write(&lane, "second").unwrap();
    }

    #[test]
    #[ignore = "its disk tells apart what reaches it: a test below runs it, in a process of its own"]
    fn an_opening_after_a_death_at_the_sync() {
        let folder = ScratchFolder::new("killed_at_sync").unwrap();
        let path = folder.new_store();
        let disk = FailingDisk::new(&path);
        disk.keep_apart_what_reaches_it();

        let mut doomed =
            FailingDisk::command("lane::tests::a_turn_that_is_killed_at_its_sync", &folder);
        doomed.env("SYNC_KILLED_STORE", &path).env("SYNC_KILLED_AT", "0");
        let killed = doomed.output().unwrap().status.signal();
        disk.mend();
        let cut_before = read(&lane(&disk.as_after_a_cut(&folder)));

        let next = lane(&path);
        let shown = read(&next);
        let after_a_cut = read(&lane(&disk.as_after_a_cut(&folder)));

        assert_eq!(killed, Some(9));
        assert_eq!(cut_before, Ok("first".into()));
        assert_eq!(
            [shown, after_a_cut],
            [(); 2].map(|()| Ok("first second".into()))
        );
    }

    #[test]
    fn a_turn_that_an_opening_shows_after_a_death_stands_after_a_cut_of_the_power() {
        let folder = ScratchFolder::new("runs_killed_at_sync").unwrap();
        FailingDisk::run("lane::tests::an_opening_after_a_death_at_the_sync", &folder);
    }

    // A reading that goes on for a while after the commit beside it has failed.
    #[test]
    #[ignore = "its disk fails: a test below runs it, in a process of its own"]
    fn a_turn_whose_commit_is_not_synced_beside_a_reading() {
        let folder = ScratchFolder::new("unsynced_beside").unwrap();
        let path = folder.new_store();
        let disk = FailingDisk::new(&path);
        let stopped = lane(&path);
        write(&stopped, "first").unwrap();
        let begun = Barrier::new(2);
        let ended = AtomicBool::new(false);

        disk.fail_next_sync();
        let reading_had_ended = thread::scope(|scope| {
            scope.spawn(|| {
                let reading = stopped.read::<(), FileFault>(|reader| {
                    let transaction = reader.transaction()?;
                    transaction.query_row("SELECT count(*) FROM word", [], |_| Ok(())).unwrap();
                    begun.wait();
                    while disk.waits_for_a_sync() {
                        thread::yield_now();
                    }
                    thread::sleep(Duration::from_millis(50));
                    ended.store(true, Ordering::Relaxed);
                    Ok(())
                });
                reading.unwrap();
            });
            begun.wait();
            let met = write(&stopped, "second");
            assert_eq!(
                met,
                Err(CallError::Unsettled(FileFault::Unsettled { code: 1034 }))
            );
            ended.load(Ordering::Relaxed)
        });
        let next = lane(&path);
        let shown = read(&next);
        let after_a_death = read(&lane(&disk.as_after_a_death(&folder)));

        assert!(reading_had_ended);
        assert_eq!(
            [shown, after_a_death],
            [(); 2].map(|()| Ok("first second".into()))
        );
    }

    // The first piece of a log's index names 4,062 pages, and a longer log needs a second. SQLite asks for it after the turn is written and synced.
    #[test]
    #[ignore = "its disk fails: a test below runs it, in a process of its own"]
    fn a_turn_whose_log_outgrows_its_index() {
        let folder = ScratchFolder::new("outgrown_index").unwrap();
        let path = folder.new_store();
        let disk = FailingDisk::new(&path);
        let stopped = lane(&path);
        write(&stopped, "first").unwrap();

        disk.end_index_at(32_768);
        let met = write(&stopped, &"second".repeat(3_000_000));
        disk.mend();
        let next = lane(&path);
        let shown = read(&next).unwrap();
        let after_a_death = read(&lane(&disk.as_after_a_death(&folder))).unwrap();

        assert_eq!(
            met,
            Err(CallError::Unsettled(FileFault::Unsettled { code: 4874 }))
        );
        assert_eq!(
            [shown.len(), after_a_death.len()],
            [(); 2].map(|()| "first ".len() + "second".len() * 3_000_000)
        );
    }

    #[test]
    fn what_the_next_opening_shows_of_an_unsettled_turn_is_what_stands_after_a_death() {
        let folder = ScratchFolder::new("runs_unsynced").unwrap();
        FailingDisk::run("lane::tests::turns_whose_commit_is_not_synced", &folder);
        let beside_a_reading = "lane::tests::a_turn_whose_commit_is_not_synced_beside_a_reading";
        FailingDisk::run(beside_a_reading, &folder);
        FailingDisk::run("lane::tests::a_turn_whose_log_outgrows_its_index", &folder);
    }
}

use std::env;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::Command;

use sync_conformance::scratch_folder::ScratchFolder;

// The disk under one store, its log and the log's index, which fails as a test says, in a process that has `failing_calls.c` before the system's own calls.
pub struct FailingDisk {
    store: PathBuf,
}

impl FailingDisk {
    pub fn new(store: &Path) -> Self {
        Self {
            store: store.into(),
        }
    }

    // One waiting test of this binary, in a process of its own whose disks can fail.
    pub fn command(waiting: &str, folder: &ScratchFolder) -> Command {
        let calls = folder.path().join("failing_calls");
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/failing_calls.c");
        let mut build = Command::new("cc");
        build.args(["-shared", "-fPIC", "-o"]).arg(&calls).arg(source);
        assert!(build.status().unwrap().success());

        let stands_before = match cfg!(target_os = "macos") {
            true => "DYLD_INSERT_LIBRARIES",
            false => "LD_PRELOAD",
        };
        let mut command = Command::new(env::current_exe().unwrap());
        command.args(["--exact", waiting, "--ignored", "--nocapture"]).env(stands_before, calls);
        command
    }

    // Runs a waiting test to its end, and fails where it does.
    pub fn run(waiting: &str, folder: &ScratchFolder) {
        let ended = Self::command(waiting, folder).output().unwrap();
        let said = [ended.stdout, ended.stderr].concat();
        let said = String::from_utf8_lossy(&said);

        assert!(said.contains("1 passed; 0 failed"), "{said}");
    }

    pub fn fail_syncs(&self) {
        File::create(self.beside_log(".no-sync")).unwrap();
    }

    pub fn fail_next_sync(&self) {
        File::create(self.beside_log(".no-next-sync")).unwrap();
    }

    // Whether the next sync is still to fail.
    pub fn waits_for_a_sync(&self) -> bool {
        self.beside_log(".no-next-sync").exists()
    }

    // Whoever syncs the log next dies there, with all it wrote and before any of it is synced.
    pub fn kill_at_the_next_sync(&self) {
        File::create(self.beside_log(".no-return")).unwrap();
    }

    // From now on the disk keeps apart what of the log has reached it, which so far is all of it.
    pub fn keep_apart_what_reaches_it(&self) {
        let log = fs::read(self.beside_log("")).unwrap_or_default();
        fs::write(self.beside_log(".disk"), log).unwrap();
        File::create(self.beside_log(".dirty")).unwrap();
    }

    // Leaves the store itself so many writes, as where the power goes after them.
    pub fn end_the_stores_writes_after(&self, writes: u64) {
        let left = self.store.with_extension("db.writes");
        File::create(left).unwrap().set_len(writes).unwrap();
    }

    // Leaves the log no room past so many bytes.
    pub fn end_log_at(&self, bytes: u64) {
        File::create(self.beside_log(".room")).unwrap().set_len(bytes).unwrap();
    }

    // Leaves the log's index no room past so many bytes.
    pub fn end_index_at(&self, bytes: u64) {
        let room = self.store.with_extension("db-shm.room");
        File::create(room).unwrap().set_len(bytes).unwrap();
    }

    pub fn log_size(&self) -> u64 {
        fs::metadata(self.beside_log("")).unwrap().len()
    }

    pub fn mend(&self) {
        for ending in [".no-sync", ".no-next-sync", ".no-return", ".room"] {
            fs::remove_file(self.beside_log(ending)).ok();
        }
        for extension in ["db.writes", "db-shm.room"] {
            fs::remove_file(self.store.with_extension(extension)).ok();
        }
    }

    // The store as its next process finds it if this one dies now: the bytes its calls have written, without the index of the log, which goes with the processes that share it.
    pub fn as_after_a_death(&self, folder: &ScratchFolder) -> PathBuf {
        self.copy_beside(&self.beside_log(""), folder)
    }

    // The store as its next process finds it if the power goes now: of the log only what has reached the disk, and of the store itself every write, which is the worst of it where the log lacks what they came from.
    pub fn as_after_a_cut(&self, folder: &ScratchFolder) -> PathBuf {
        self.copy_beside(&self.beside_log(".disk"), folder)
    }

    fn copy_beside(&self, log: &Path, folder: &ScratchFolder) -> PathBuf {
        let left = folder.new_store();
        fs::copy(&self.store, &left).unwrap();
        // The last connection to close takes the log away.
        if log.exists() {
            fs::copy(log, left.with_extension("db-wal")).unwrap();
        }
        left
    }

    fn beside_log(&self, ending: &str) -> PathBuf {
        self.store.with_extension(format!("db-wal{ending}"))
    }
}

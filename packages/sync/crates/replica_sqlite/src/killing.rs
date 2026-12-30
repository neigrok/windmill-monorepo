use std::io::{self, BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{self, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::{env, fs};

use rusqlite::Connection;
use rusqlite::trace::{TraceEvent, TraceEventCodes};
use sync_conformance::scratch_folder::ScratchFolder;

// Writes that are killed: each is made once in full, to learn its statements, and then by one process for each of them, which is killed as that statement is about to run, and by one more that is killed after the last.
pub struct KilledWrites {
    statements: Vec<String>,
    // How many statements each process ran.
    places: Vec<usize>,
    // The file each process left, before anything else opens it, and the bytes of the log beside it.
    stores: Vec<(PathBuf, u64)>,
}

impl KilledWrites {
    // The test that waits makes the write over the file its process is told of. Each process has a copy of the seeded one.
    pub fn new(
        statements: Receiver<String>,
        waiting: &str,
        seeded: &Path,
        folder: &ScratchFolder,
    ) -> Self {
        let statements: Vec<String> = statements.iter().collect();
        let everywhere: Vec<usize> = (0..=statements.len()).collect();
        Self::killed(statements, &everywhere, waiting, seeded, folder)
    }

    // The same of a write of many turns, whose processes are killed only as a turn is about to commit and once it has.
    pub fn around_commits(
        statements: Receiver<String>,
        waiting: &str,
        seeded: &Path,
        folder: &ScratchFolder,
    ) -> Self {
        let statements: Vec<String> = statements.iter().collect();
        let commits = statements.iter().enumerate().filter(|(_, ran)| *ran == "COMMIT");
        let places: Vec<usize> = commits.flat_map(|(place, _)| [place, place + 1]).collect();
        Self::killed(statements, &places, waiting, seeded, folder)
    }

    fn killed(
        statements: Vec<String>,
        places: &[usize],
        waiting: &str,
        seeded: &Path,
        folder: &ScratchFolder,
    ) -> Self {
        let killed = places.iter().map(|ran| {
            let store = folder.new_store();
            fs::copy(seeded, &store).unwrap();

            let mut write = Command::new(env::current_exe().unwrap());
            write
                .args(["--exact", waiting, "--ignored", "--nocapture"])
                .env("SYNC_KILLED_STORE", &store)
                .env("SYNC_KILLED_AT", (ran + 1).to_string());
            DoomedWrite::kill(&mut write);

            let log = fs::metadata(store.with_extension("db-wal")).unwrap().len();
            (store, log)
        });
        let stores = killed.collect();

        Self {
            statements,
            places: places.to_vec(),
            stores,
        }
    }

    // Every statement a connection runs from now on, until it is closed.
    pub fn watch_statements(connection: &mut Connection) -> Receiver<String> {
        let (ran, statements) = mpsc::channel();
        let tell = move |event: TraceEvent<'_>| {
            if let TraceEvent::Stmt(_, statement) = event {
                ran.send(statement.to_string()).unwrap();
            }
        };
        connection.trace_v2(TraceEventCodes::SQLITE_TRACE_STMT, Some(tell)).unwrap();
        statements
    }

    pub fn statements(&self) -> &[String] {
        &self.statements
    }

    // How many turns the process of a place had committed.
    pub fn commits(&self, place: usize) -> usize {
        let ran = self.statements[..self.places[place]].iter();
        ran.filter(|statement| *statement == "COMMIT").count()
    }

    pub fn stores(&self) -> &[(PathBuf, u64)] {
        &self.stores
    }
}

// The write of one such process: the file it is made over and the statement it is killed at, both as its environment has them.
pub struct DoomedWrite {
    store: PathBuf,
    killed_at: usize,
}

impl DoomedWrite {
    pub fn new() -> Self {
        Self {
            store: env::var("SYNC_KILLED_STORE").unwrap().into(),
            killed_at: env::var("SYNC_KILLED_AT").unwrap().parse().unwrap(),
        }
    }

    pub fn store(&self) -> &Path {
        &self.store
    }

    // Runs the process of one until it waits, kills it, and answers the lines it had said.
    pub fn kill(command: &mut Command) -> Vec<String> {
        let mut write = command.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let mut said = BufReader::new(write.stdout.take().unwrap()).lines().map(Result::unwrap);

        let mut heard = Vec::new();
        loop {
            let line = said.next().expect("it ended before it waited");
            if line.ends_with("waits to be killed") {
                break;
            }
            heard.push(line);
        }

        write.kill().unwrap();
        write.wait().unwrap();
        heard
    }

    // Counts the statements a connection runs from now on, and waits at the one it is killed at.
    pub fn count(&self, connection: &mut Connection) {
        let killed_at = self.killed_at;
        let mut statements = 0;
        let count = move |_: TraceEvent<'_>| {
            statements += 1;
            if statements == killed_at {
                Self::wait();
            }
        };
        connection.trace_v2(TraceEventCodes::SQLITE_TRACE_STMT, Some(count)).unwrap();
    }

    // Where the test that kills it is gone itself, its end of the pipe closes and nothing is left waiting.
    pub fn wait() {
        println!("waits to be killed");
        io::stdin().read_line(&mut String::new()).unwrap();
        process::exit(1);
    }
}

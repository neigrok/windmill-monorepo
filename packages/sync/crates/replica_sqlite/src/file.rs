use std::path::{Path, PathBuf};

use rusqlite::config::DbConfig;
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags, TransactionBehavior};
use sync_replica::replica::Replica;

use crate::connections::{Reader, Writer};
use crate::errors::OpenError;

// What the files of one kind are told by, in the header of each, and what one is made with.
pub(crate) struct FileKind {
    application: i64,
    layout: u64,
    tables: &'static str,
}

impl FileKind {
    // Four letters tell this library's files of the kind from every other file, and the layout those this build reads from older and newer ones. The statements make each table where it is not there: another opening may have made it since the file was judged.
    pub fn new(letters: [u8; 4], layout: u64, tables: &'static str) -> Self {
        Self {
            application: i64::from(i32::from_be_bytes(letters)),
            layout,
            tables,
        }
    }
}

// A file of ours by its path: whose it is, the layout it holds, and what each connection to it is set to.
pub(crate) struct DatabaseFile {
    path: PathBuf,
    kind: FileKind,
}

impl DatabaseFile {
    // What each connection is set to, and what SQLite then answers of it. Past ordinary turns the log grows with one large body, so it is cut back to 4 MiB, a little over the 1,000 pages at which SQLite moves it into the file: less would cut and grow it at every turn of the log.
    const SETTINGS: [(&'static str, &'static str, &'static str); 7] = [
        ("busy_timeout", "5000", "5000"),
        ("journal_mode", "WAL", "wal"),
        ("synchronous", "FULL", "2"),
        ("foreign_keys", "ON", "1"),
        ("temp_store", "MEMORY", "2"),
        ("secure_delete", "ON", "1"),
        ("journal_size_limit", "4194304", "4194304"),
    ];

    pub fn new(path: &Path, kind: FileKind) -> Self {
        Self {
            path: path.into(),
            kind,
        }
    }

    // The connection that writes. A file that is not there or holds nothing becomes one of its kind, whole or not at all; one that is another's, or of a layout this build does not read, is judged before anything is set on it and left as it is.
    pub fn open_writer(&self) -> Result<Writer, OpenError> {
        let access = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE;
        let mut connection = self.connect(access)?;

        let made = self.is_made(&connection)?;
        Self::set(&connection)?;

        if !made {
            let immediate = TransactionBehavior::Immediate;
            let making =
                connection.transaction_with_behavior(immediate).map_err(OpenError::file)?;
            let numbers = format!(
                "PRAGMA application_id = {}; PRAGMA user_version = {};",
                self.kind.application, self.kind.layout
            );
            making.execute_batch(self.kind.tables).map_err(OpenError::file)?;
            making.execute_batch(&numbers).map_err(OpenError::file)?;
            making.commit().map_err(OpenError::file)?;
        }

        Writer::new(connection).map_err(OpenError::File)
    }

    // Another connection that writes, to a file that was made before.
    pub fn reopen_writer(&self) -> Result<Writer, OpenError> {
        let connection = self.open_made(OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        Writer::new(connection).map_err(OpenError::File)
    }

    // A connection that only reads, to a file that was made before.
    pub fn open_reader(&self) -> Result<Reader, OpenError> {
        self.open_made(OpenFlags::SQLITE_OPEN_READ_ONLY).map(Reader::new)
    }

    // A file that is gone by now, or holds nothing, is not made anew: whoever opens it again would go on over an empty one as if nothing had been lost.
    fn open_made(&self, access: OpenFlags) -> Result<Connection, OpenError> {
        let connection = self.connect(access)?;

        if !self.is_made(&connection)? {
            return Err(OpenError::Unmade);
        }
        Self::set(&connection)?;

        Ok(connection)
    }

    // A connection that leaves the file's log where it is as it closes: only one that knows the log to be on the disk may move it into the file (`Writer`). That is said before anything is asked of the file, since one that is refused closes too.
    fn connect(&self, access: OpenFlags) -> Result<Connection, OpenError> {
        let flags = access | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let connection = Connection::open_with_flags(&self.path, flags).map_err(OpenError::file)?;

        let leaves_log = DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE;
        connection.set_db_config(leaves_log, true).map_err(OpenError::file)?;
        Ok(connection)
    }

    // Whether the file is one of its kind and of this build's layout already. One that is not holds nothing yet, or is refused.
    fn is_made(&self, connection: &Connection) -> Result<bool, OpenError> {
        let header = "SELECT (SELECT application_id FROM pragma_application_id), \
                      (SELECT user_version FROM pragma_user_version), \
                      (SELECT count(*) FROM sqlite_schema)";
        let header = connection.query_row(header, [], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        });
        let header: (i64, i64, i64) = header.map_err(OpenError::file)?;

        let (application, layout, _) = header;
        if header == (0, 0, 0) {
            return Ok(false);
        }
        if application != self.kind.application {
            return Err(OpenError::Foreign { application });
        }
        if u64::try_from(layout) != Ok(self.kind.layout) {
            return Err(OpenError::Layout {
                found: layout,
                reads: self.kind.layout,
            });
        }

        Ok(true)
    }

    // Every setting, each read back once it is set: SQLite answers a word it does not take, and a mode it cannot enter, without an error.
    fn set(connection: &Connection) -> Result<(), OpenError> {
        for (name, asked, expected) in Self::SETTINGS {
            connection.pragma_update(None, name, asked).map_err(OpenError::file)?;

            let answered = connection.pragma_query_value(None, name, |row| {
                let answered = match row.get_ref(0)? {
                    ValueRef::Integer(number) => number.to_string(),
                    ValueRef::Text(text) => String::from_utf8_lossy(text).into_owned(),
                    ValueRef::Null | ValueRef::Real(_) | ValueRef::Blob(_) => String::new(),
                };
                Ok(answered)
            });
            let answered: String = answered.map_err(OpenError::file)?;
            if answered != expected {
                return Err(OpenError::Setting {
                    name,
                    asked,
                    answered,
                });
            }
        }

        Ok(())
    }
}

// The file of one product's store, by its path: the replica's records and what they are found by.
pub struct StoreFile {
    database: DatabaseFile,
}

impl StoreFile {
    // A body may be a photo, so its table is found by an index that holds no body. A table without a rowid would keep each photo beside its neighbours' keys.
    const TABLES: &'static str = "
        CREATE TABLE IF NOT EXISTS body (
            id INTEGER PRIMARY KEY,
            place BLOB NOT NULL UNIQUE,
            value BLOB NOT NULL
        ) STRICT;

        CREATE TABLE IF NOT EXISTS search (
            place BLOB NOT NULL,
            body INTEGER NOT NULL REFERENCES body (id) ON DELETE CASCADE,
            PRIMARY KEY (place, body)
        ) STRICT, WITHOUT ROWID;

        CREATE INDEX IF NOT EXISTS search_by_body ON search (body);";

    pub fn new(path: &Path) -> Self {
        let kind = FileKind::new(*b"sync", Replica::layout(), Self::TABLES);
        Self {
            database: DatabaseFile::new(path, kind),
        }
    }

    // The connection that writes, over a store that is made where the file holds nothing.
    pub fn open_writer(&self) -> Result<Writer, OpenError> {
        self.database.open_writer()
    }

    // A connection that only reads a store its writer has made.
    pub fn open_reader(&self) -> Result<Reader, OpenError> {
        self.database.open_reader()
    }

    pub(crate) fn into_database(self) -> DatabaseFile {
        self.database
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::Barrier;
    use std::thread;

    use sync_conformance::scratch_folder::ScratchFolder;

    use super::*;
    use crate::errors::FileFault;
    use crate::failing::FailingDisk;

    // What each file is opened as by a writer and then by a reader, and whether the writer left it and its log as they were.
    #[test]
    fn a_file_that_holds_nothing_becomes_a_store_and_one_that_is_none_of_ours_is_left_as_it_is() {
        let folder = ScratchFolder::new("opened_files").unwrap();
        let raw = |statements: &str| {
            let path = folder.new_store();
            Connection::open(&path).unwrap().execute_batch(statements).unwrap();
            path
        };
        let ours = |statements: &str| {
            let path = folder.new_store();
            StoreFile::new(&path).open_writer().unwrap();
            Connection::open(&path).unwrap().execute_batch(statements).unwrap();
            path
        };
        let logged = |statements: &str| {
            let path = ours("");
            let connection = Connection::open(&path).unwrap();
            connection.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true).unwrap();
            connection.execute_batch(statements).unwrap();
            path
        };
        let holding = |bytes: &[u8]| {
            let path = folder.new_store();
            fs::write(&path, bytes).unwrap();
            path
        };
        let opened = |path: PathBuf| {
            let stands = || {
                let log = fs::read(path.with_extension("db-wal"));
                (fs::read(&path).ok(), log.unwrap_or_default())
            };
            let before = stands();
            let writer = StoreFile::new(&path).open_writer().map(drop);
            let left_alone = stands() == before;
            let reader = StoreFile::new(&path).open_reader().map(drop);
            (writer, reader, left_alone)
        };

        let new = opened(folder.new_store());
        let empty = opened(holding(b""));
        let cut_short = opened(raw("PRAGMA journal_mode = WAL;"));
        let again = opened(ours(""));
        assert_eq!(
            [new, empty, cut_short, again],
            [false, false, false, true].map(|left_alone| (Ok(()), Ok(()), left_alone))
        );

        let other_layout = |found: i64| OpenError::Layout { found, reads: 1 };
        let foreign = |application: i64| OpenError::Foreign { application };
        let no_database = OpenError::File(FileFault::Damaged { code: 26 });
        let refused = [
            (ours("PRAGMA user_version = 0;"), other_layout(0)),
            (ours("PRAGMA user_version = 2;"), other_layout(2)),
            (logged("PRAGMA user_version = 3;"), other_layout(3)),
            (raw("CREATE TABLE note (text TEXT);"), foreign(0)),
            (raw("PRAGMA user_version = 1;"), foreign(0)),
            (raw("PRAGMA application_id = 7;"), foreign(7)),
            (holding(&b"Dear diary, ".repeat(1_000)), no_database),
        ];
        for (path, why) in refused {
            assert_eq!(opened(path), (Err(why.clone()), Err(why), true));
        }
    }

    // A file is made whole or not at all: wherever a disk without room cuts its making, the next opening makes it.
    #[test]
    #[ignore = "its disk fails: the test below runs it, in a process of its own"]
    fn openings_that_find_no_room() {
        let folder = ScratchFolder::new("no_room_to_make").unwrap();
        let opened = |path: &Path| StoreFile::new(path).open_writer().map(drop);

        let mut cuts = 0;
        for end in (0..).step_by(500) {
            let path = folder.new_store();
            let disk = FailingDisk::new(&path);
            disk.end_log_at(end);
            let cut = opened(&path);
            disk.mend();
            if cut.is_ok() {
                break;
            }

            assert_eq!(cut, Err(OpenError::File(FileFault::Full { code: 13 })));
            assert_eq!(opened(&path), Ok(()));
            cuts += 1;
        }

        // The five pages of a new store, each with its header, behind the log's own.
        assert_eq!(cuts, (32 + 5 * (24 + 4_096_u64)).div_ceil(500));
    }

    #[test]
    fn a_store_whose_making_found_no_room_is_made_by_the_next_opening() {
        let folder = ScratchFolder::new("runs_no_room_to_make").unwrap();
        FailingDisk::run("file::tests::openings_that_find_no_room", &folder);
    }

    // SQLite does not wait where two connections turn a file's log on at once: all but one may be told that it is busy, and find the store made when they ask again.
    #[test]
    fn openings_that_meet_at_a_new_file_make_one_store_between_them() {
        let folder = ScratchFolder::new("met_openings").unwrap();
        let together = Barrier::new(4);
        let opening_alone = |path: &Path| StoreFile::new(path).open_writer().map(drop);

        for _ in 0..20 {
            let path = folder.new_store();
            let opening = || {
                together.wait();
                opening_alone(&path)
            };
            let opened = thread::scope(|scope| {
                let openings = [(); 4].map(|()| scope.spawn(opening));
                openings.map(|opening| opening.join().unwrap())
            });

            let busy = OpenError::File(FileFault::Busy { code: 5 });
            assert!(opened.contains(&Ok(())));
            assert!(opened.iter().all(|opened| [Ok(()), Err(busy.clone())].contains(opened)));
            assert_eq!(opening_alone(&path), Ok(()));
        }
    }

    #[test]
    fn a_reader_makes_no_store_and_a_setting_sqlite_does_not_take_opens_none() {
        let folder = ScratchFolder::new("unopened_files").unwrap();
        let missing = folder.new_store();
        let empty = folder.new_store();
        fs::write(&empty, b"").unwrap();

        let no_file = StoreFile::new(&missing).open_reader().err();
        let no_store = StoreFile::new(&empty).open_reader().err();
        // A database in memory keeps no log, and SQLite says so only where it is asked again.
        let no_log = StoreFile::new(Path::new(":memory:")).open_writer().err();

        let cannot_open = OpenError::File(FileFault::Failed { code: 14 });
        let stays_in_memory = OpenError::Setting {
            name: "journal_mode",
            asked: "WAL",
            answered: "memory".into(),
        };
        assert_eq!(
            [no_file, no_store, no_log],
            [cannot_open, OpenError::Unmade, stays_in_memory].map(Some)
        );
        assert!(!missing.exists());
    }

    // A layout is what stands here: to change it is to give it another number.
    #[test]
    fn a_store_is_made_of_these_and_a_reader_writes_to_none_of_them() {
        let folder = ScratchFolder::new("made_of").unwrap();
        let file = StoreFile::new(&folder.new_store());
        file.open_writer().unwrap();
        let mut reader = file.open_reader().unwrap();
        let reading = reader.transaction().unwrap();

        let made =
            "SELECT group_concat(type || ' ' || name, ', ' ORDER BY rowid) FROM sqlite_schema";
        let made: String = reading.query_row(made, [], |row| row.get(0)).unwrap();
        let written = reading.execute("DELETE FROM body", []).map_err(FileFault::new);

        assert_eq!(
            made,
            "table body, index sqlite_autoindex_body_1, table search, index search_by_body"
        );
        assert_eq!(written, Err(FileFault::Failed { code: 8 }));
    }

    // The SQLite the tests run over is the one that ships, so what it was built with is held here. `POWERSAFE_OVERWRITE` is named only where it is off: a commit's last frame is then repeated up to the next sector, and a disk that is full by then fails a commit that stands.
    #[test]
    fn sqlite_is_built_with_what_a_store_rests_on_and_nothing_it_does_not_ask_for() {
        let connection = Connection::open_in_memory().unwrap();
        let mut built = connection.prepare("PRAGMA compile_options").unwrap();
        let built = built.query_map([], |row| row.get(0)).unwrap();
        let built: Vec<String> = built.map(Result::unwrap).collect();

        let chosen = built.iter().filter(|option| {
            let chosen = ["ENABLE_", "OMIT_", "POWERSAFE_", "SOUNDEX"];
            chosen.iter().any(|chosen| option.starts_with(chosen))
        });
        assert_eq!(
            chosen.collect::<Vec<&String>>(),
            [
                "ENABLE_API_ARMOR",
                "ENABLE_DBSTAT_VTAB",
                "OMIT_DATETIME_FUNCS",
                "OMIT_DEPRECATED",
                "OMIT_DESERIALIZE",
                "OMIT_JSON",
                "OMIT_LOAD_EXTENSION",
                "OMIT_SHARED_CACHE"
            ]
        );
    }
}

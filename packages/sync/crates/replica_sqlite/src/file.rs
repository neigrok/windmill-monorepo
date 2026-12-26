use std::path::{Path, PathBuf};

use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags, TransactionBehavior};
use sync_replica::replica::Replica;

use crate::connections::{Reader, Writer};
use crate::errors::OpenError;

// A store's file by its path: whose it is, the layout it holds, and what each connection to it is set to.
pub struct StoreFile {
    path: PathBuf,
}

impl StoreFile {
    // The number in the header of each file this library makes, by which another program's is told from it.
    const APPLICATION: i64 = i32::from_be_bytes(*b"sync") as i64;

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

    // A body may be a photo, so its table is found by an index that holds no body. A table without a rowid would keep each photo beside its neighbours' keys. Each is made where it is not there: another opening may have made them since the file was judged.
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
        Self { path: path.into() }
    }

    // The connection that writes. A file that is not there or holds nothing becomes a store, whole or not at all; one that is another program's, or of a layout this build does not read, is judged before anything is set on it and left as it is.
    pub fn open_writer(&self) -> Result<Writer, OpenError> {
        let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_CREATE
            | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let mut connection =
            Connection::open_with_flags(&self.path, flags).map_err(OpenError::file)?;

        let made = Self::is_made(&connection)?;
        Self::set(&connection)?;

        if !made {
            let immediate = TransactionBehavior::Immediate;
            let making =
                connection.transaction_with_behavior(immediate).map_err(OpenError::file)?;
            let numbers = format!(
                "PRAGMA application_id = {}; PRAGMA user_version = {};",
                Self::APPLICATION,
                Replica::layout()
            );
            making.execute_batch(Self::TABLES).map_err(OpenError::file)?;
            making.execute_batch(&numbers).map_err(OpenError::file)?;
            making.commit().map_err(OpenError::file)?;
        }

        Ok(Writer::new(connection))
    }

    // A connection that only reads a store its writer has made.
    pub fn open_reader(&self) -> Result<Reader, OpenError> {
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let connection = Connection::open_with_flags(&self.path, flags).map_err(OpenError::file)?;

        if !Self::is_made(&connection)? {
            return Err(OpenError::Unmade);
        }
        Self::set(&connection)?;

        Ok(Reader::new(connection))
    }

    // Whether the file is a store of this build's layout already. One that is not holds nothing yet, or is refused.
    fn is_made(connection: &Connection) -> Result<bool, OpenError> {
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
        if application != Self::APPLICATION {
            return Err(OpenError::Foreign { application });
        }
        if u64::try_from(layout) != Ok(Replica::layout()) {
            return Err(OpenError::Layout {
                found: layout,
                reads: Replica::layout(),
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

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::Barrier;
    use std::thread;

    use sync_conformance::scratch_folder::ScratchFolder;

    use super::*;
    use crate::errors::FileFault;

    // What each file is opened as by a writer and then by a reader, and whether the writer left it and its folder as they were.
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
        let holding = |bytes: &[u8]| {
            let path = folder.new_store();
            fs::write(&path, bytes).unwrap();
            path
        };
        let opened = |path: PathBuf| {
            let stands = || {
                let files = fs::read_dir(folder.path()).unwrap().count();
                (fs::read(&path).ok(), files)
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

        let newer = OpenError::Layout { found: 2, reads: 1 };
        let foreign = |application: i64| OpenError::Foreign { application };
        let no_database = OpenError::File(FileFault::Damaged { code: 26 });
        let refused = [
            (ours("PRAGMA user_version = 2;"), newer),
            (raw("CREATE TABLE note (text TEXT);"), foreign(0)),
            (raw("PRAGMA user_version = 1;"), foreign(0)),
            (raw("PRAGMA application_id = 7;"), foreign(7)),
            (holding(&b"Dear diary, ".repeat(1_000)), no_database),
        ];
        for (path, why) in refused {
            assert_eq!(opened(path), (Err(why.clone()), Err(why), true));
        }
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

    // The SQLite the tests run over is the one that ships, so what it was built with is held here.
    #[test]
    fn sqlite_is_built_with_nothing_a_store_does_not_ask_for() {
        let connection = Connection::open_in_memory().unwrap();
        let mut built = connection.prepare("PRAGMA compile_options").unwrap();
        let built = built.query_map([], |row| row.get(0)).unwrap();
        let built: Vec<String> = built.map(Result::unwrap).collect();

        let chosen = built.iter().filter(|option| {
            ["ENABLE_", "OMIT_", "SOUNDEX"].iter().any(|chosen| option.starts_with(chosen))
        });
        assert_eq!(
            chosen.collect::<Vec<&String>>(),
            [
                "ENABLE_API_ARMOR",
                "ENABLE_DBSTAT_VTAB",
                "OMIT_LOAD_EXTENSION"
            ]
        );
    }
}

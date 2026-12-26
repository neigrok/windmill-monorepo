use std::error::Error;
use std::fmt;

use rusqlite::ffi;
use sync_replica::errors::{AnswerError, BodyError, KeyBytesError, NothingNew, Refusal};
use sync_replica::identity::IdKind;

// What a store's file did instead of answering. Of SQLite's own report it keeps the code alone: the message may quote what it stumbled over.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileFault {
    // No room for what was to be written.
    Full { code: i32 },
    // The bytes are no database, or one page of them contradicts another.
    Damaged { code: i32 },
    // Another connection held what this one needed, past the wait or where SQLite does not wait.
    Busy { code: i32 },
    Failed { code: i32 },
    // A value of another type than its strict column's, which only a damaged file holds.
    Mistyped,
    // A key no build of this library wrote.
    Key(KeyBytesError),
    // A record its selection could not have found, which is this crate's bug.
    Answer(AnswerError),
}

impl FileFault {
    pub(crate) fn new(error: rusqlite::Error) -> Self {
        let Some(failure) = error.sqlite_error() else {
            return Self::Mistyped;
        };

        // The low byte of a code is its kind, and the rest says which of the kind it is.
        let code = failure.extended_code.get();
        match code & 0xff {
            ffi::SQLITE_FULL => Self::Full { code },
            ffi::SQLITE_CORRUPT | ffi::SQLITE_NOTADB => Self::Damaged { code },
            ffi::SQLITE_BUSY | ffi::SQLITE_LOCKED => Self::Busy { code },
            _ => Self::Failed { code },
        }
    }
}

impl fmt::Display for FileFault {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Full { code } => {
                write!(formatter, "the store's file has no room (SQLite's {code})")
            }
            Self::Damaged { code } => {
                write!(formatter, "the store's file is damaged (SQLite's {code})")
            }
            Self::Busy { code } => write!(
                formatter,
                "another connection holds the store (SQLite's {code})"
            ),
            Self::Failed { code } => {
                write!(formatter, "the store's file failed (SQLite's {code})")
            }
            Self::Mistyped => formatter
                .write_str("the store's file is damaged: a value is not of its column's type"),
            Self::Key(error) => write!(formatter, "the store's file holds no key: {error}"),
            Self::Answer(error) => write!(formatter, "the store answered wrongly: {error}"),
        }
    }
}

impl Error for FileFault {}

// Why a file was not opened as a store. Nothing was written to one that is another's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OpenError {
    File(FileFault),
    // It holds nothing yet, and a reader makes no store.
    Unmade,
    // Another program made it, by the number in its header.
    Foreign {
        application: i64,
    },
    // A store of a layout this build does not read: a newer build's, unless its number is less.
    Layout {
        found: i64,
        reads: u64,
    },
    // SQLite took a setting for another than was asked, and reports no error of it.
    Setting {
        name: &'static str,
        asked: &'static str,
        answered: String,
    },
}

impl OpenError {
    pub(crate) fn file(error: rusqlite::Error) -> Self {
        Self::File(FileFault::new(error))
    }
}

impl fmt::Display for OpenError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::File(fault) => write!(formatter, "{fault}"),
            Self::Unmade => formatter.write_str("the file holds no store yet"),
            Self::Foreign { application } => write!(
                formatter,
                "the file is another program's, of the application id {application}"
            ),
            Self::Layout { found, reads } => write!(
                formatter,
                "the store is of layout {found}, and this build reads layout {reads}"
            ),
            Self::Setting {
                name,
                asked,
                answered,
            } => write!(
                formatter,
                "`{name}` was set to {asked}, and SQLite answers {answered}"
            ),
        }
    }
}

impl Error for OpenError {}

// Why a turn ended with nothing written and nothing answered.
#[derive(Clone, Debug, PartialEq)]
pub enum TurnError {
    File(FileFault),
    Refused(Refusal),
    Corrupt(BodyError),
    NothingNew(NothingNew),
    // Every row is in, the call lacks ids, and the random source it was handed gave none to mint them from.
    LacksIds {
        call: &'static str,
        kinds: Vec<IdKind>,
    },
    // Or it lacks this many random bytes more, and the source gave none.
    LacksDraws {
        call: &'static str,
        draws: usize,
    },
}

impl fmt::Display for TurnError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::File(fault) => write!(formatter, "{fault}"),
            Self::Refused(refusal) => write!(formatter, "the replica refused: {refusal}"),
            Self::Corrupt(error) => write!(formatter, "the store is corrupt: {error}"),
            Self::NothingNew(error) => write!(formatter, "{error}"),
            Self::LacksIds { call, kinds } => {
                let kinds: Vec<&str> = kinds.iter().map(|kind| kind.name()).collect();
                write!(
                    formatter,
                    "`{call}` lacks ids, and no random bytes were given to mint them from: {}",
                    kinds.join(", ")
                )
            }
            Self::LacksDraws { call, draws } => {
                write!(
                    formatter,
                    "`{call}` lacks {draws} random bytes, and none were given"
                )
            }
        }
    }
}

impl Error for TurnError {}

// What stopped an engine, which answers nothing more until a new one opens the store.
#[derive(Clone, Debug, PartialEq)]
pub enum Stop {
    // The store holds a body no call goes on past and nobody else holds.
    Corrupt(BodyError),
    // Two turns panicked, one after the other.
    Panicked,
}

impl fmt::Display for Stop {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Corrupt(error) => write!(formatter, "its store is corrupt: {error}"),
            Self::Panicked => formatter.write_str("two turns panicked, one after the other"),
        }
    }
}

// Why an engine did not answer a call. Nothing was written, and it holds the instance it held.
#[derive(Clone, Debug, PartialEq)]
pub enum EngineError {
    // The store's file did not open. A later call opens it again.
    Open(OpenError),
    // This call's own turn, or its reading, ended so.
    Turn(TurnError),
    // An earlier call stopped the engine, and this one was not begun.
    Stopped(Stop),
}

impl fmt::Display for EngineError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Open(error) => write!(formatter, "the store did not open: {error}"),
            Self::Turn(error) => write!(formatter, "{error}"),
            Self::Stopped(stop) => write!(formatter, "the engine has stopped: {stop}"),
        }
    }
}

impl Error for EngineError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fault_keeps_the_code_of_sqlites_report_and_none_of_its_words() {
        let reported = |code: i32| {
            let message = Some("Dear diary".to_string());
            FileFault::new(rusqlite::Error::SqliteFailure(
                ffi::Error::new(code),
                message,
            ))
        };
        let mistyped = rusqlite::Error::InvalidColumnName("Dear diary".into());

        let faults = [
            reported(ffi::SQLITE_FULL),
            reported(ffi::SQLITE_NOTADB),
            reported(ffi::SQLITE_CORRUPT_INDEX),
            reported(ffi::SQLITE_BUSY_SNAPSHOT),
            reported(ffi::SQLITE_IOERR_FSYNC),
            FileFault::new(mistyped),
        ];
        let told = faults.each_ref().map(|fault| format!("{fault} · {fault:?}"));

        assert_eq!(
            told,
            [
                "the store's file has no room (SQLite's 13) · Full { code: 13 }",
                "the store's file is damaged (SQLite's 26) · Damaged { code: 26 }",
                "the store's file is damaged (SQLite's 779) · Damaged { code: 779 }",
                "another connection holds the store (SQLite's 517) · Busy { code: 517 }",
                "the store's file failed (SQLite's 1034) · Failed { code: 1034 }",
                "the store's file is damaged: a value is not of its column's type · Mistyped",
            ]
        );
    }
}

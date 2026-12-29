use std::error::Error;
use std::{fmt, io};

use rusqlite::ffi;
use sync_replica::errors::{
    AnswerError, BodyError, FrameFault, KeyBytesError, NothingNew, Refusal,
};
use sync_replica::identity::IdKind;
use sync_replica::model::unread_scopes::UnreadScopes;
use sync_replica::outcome::ActRefusal;

// How a call may end without an answer, and what then stops every call after it.
pub(crate) trait Ending {
    fn stop(&self) -> Option<Stop>;
}

// What a file did instead of answering. Of SQLite's own report it keeps the code alone: the message may quote what it stumbled over.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileFault {
    // No room for what was to be written.
    Full { code: i32 },
    // The bytes are no database, or one page of them contradicts another.
    Damaged { code: i32 },
    // Another connection held what this one needed, past the wait or where SQLite does not wait.
    Busy { code: i32 },
    Failed { code: i32 },
    // The commit failed at a point where the whole turn may stand in the log already: whether it was written is for the file to say, once it is opened again.
    Unsettled { code: i32 },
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

    // SQLite marks a turn's last page in the log as committed, syncs the log and enters the turn in the log's index, in this order. So a commit that failed may have left the whole turn in the log, whatever code it failed with but one: a page that found no room was not written whole.
    pub(crate) fn at_commit(error: rusqlite::Error) -> Self {
        let code =
            error.sqlite_error().map_or(ffi::SQLITE_ERROR, |failure| failure.extended_code.get());

        match code {
            ffi::SQLITE_FULL => Self::Full { code },
            _ => Self::Unsettled { code },
        }
    }

    // What a call of this crate's own met at the log, under the code SQLite has for the same call of its own.
    pub(crate) fn at_log(error: &io::Error, code: i32) -> Self {
        if error.kind() == io::ErrorKind::StorageFull {
            return Self::Full {
                code: ffi::SQLITE_FULL,
            };
        }

        Self::Failed { code }
    }
}

impl fmt::Display for FileFault {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Full { code } => {
                write!(formatter, "the file has no room (SQLite's {code})")
            }
            Self::Damaged { code } => {
                write!(formatter, "the file is damaged (SQLite's {code})")
            }
            Self::Busy { code } => write!(
                formatter,
                "another connection holds the file (SQLite's {code})"
            ),
            Self::Failed { code } => {
                write!(formatter, "the file failed (SQLite's {code})")
            }
            Self::Unsettled { code } => write!(
                formatter,
                "it is not known whether this was written: the commit failed (SQLite's {code}), \
                 and the file has to be opened again and asked"
            ),
            Self::Mistyped => {
                formatter.write_str("the file is damaged: a value is not of its column's type")
            }
            Self::Key(error) => write!(formatter, "the file holds what is no key: {error}"),
            Self::Answer(error) => write!(formatter, "the file answered wrongly: {error}"),
        }
    }
}

impl Error for FileFault {}

impl Ending for FileFault {
    // Bytes that no build wrote do not mend by themselves, and what a commit left is read from the file only as it is opened. What found no room or another in its way may find it otherwise the next time.
    fn stop(&self) -> Option<Stop> {
        match self {
            Self::Damaged { .. } | Self::Mistyped | Self::Key(_) => {
                Some(Stop::Damaged(self.clone()))
            }
            Self::Unsettled { .. } => Some(Stop::Unsettled(self.clone())),
            Self::Full { .. } | Self::Busy { .. } | Self::Failed { .. } | Self::Answer(_) => None,
        }
    }
}

// Why a file was not opened as one of its kind. Nothing was written to one that is another's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OpenError {
    File(FileFault),
    // It holds nothing, and only the first opening makes one.
    Unmade,
    // Another program made it, or this library as a file of another kind, by the number in its header.
    Foreign {
        application: i64,
    },
    // A file of a layout this build does not read: a newer build's, unless its number is less.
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
            Self::Unmade => formatter.write_str("the file holds nothing"),
            Self::Foreign { application } => write!(
                formatter,
                "the file is of another kind, by the application id {application} in its header"
            ),
            Self::Layout { found, reads } => write!(
                formatter,
                "the file is of layout {found}, and this build reads layout {reads}"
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

impl Ending for OpenError {
    fn stop(&self) -> Option<Stop> {
        match self {
            Self::File(fault) => fault.stop(),
            Self::Unmade | Self::Foreign { .. } | Self::Layout { .. } | Self::Setting { .. } => {
                None
            }
        }
    }
}

// Why a turn ended with nothing answered, and with nothing written unless its file says that this is not known.
#[derive(Clone, Debug, PartialEq)]
pub enum TurnError {
    File(FileFault),
    Refused(Refusal),
    // A segment of the act so far is refused by a rule of the device, and nothing is read through it.
    ActRefused(ActRefusal),
    // The store holds scopes no call reads past and the server gives again. The caller has the engine forget them, in a turn of its own, and makes its call again.
    Forgets(UnreadScopes),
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
    // A product's function asked what is no question of its store, such as a type its scope does not hold: that function's bug.
    Question(FrameFault),
}

// A function makes its questions as it runs, so one it cannot make ends it as one that failed does.
impl From<FrameFault> for TurnError {
    fn from(fault: FrameFault) -> Self {
        Self::Question(fault)
    }
}

impl fmt::Display for TurnError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::File(fault) => write!(formatter, "{fault}"),
            Self::Refused(refusal) => write!(formatter, "the replica refused: {refusal}"),
            Self::ActRefused(refusal) => {
                write!(
                    formatter,
                    "segment {} of the act is refused",
                    refusal.segment()
                )
            }
            Self::Forgets(unread) => {
                let tables: Vec<&str> = unread.tables().iter().copied().collect();
                write!(
                    formatter,
                    "{} scopes are to be forgotten, for what does not decode of: {}",
                    unread.scopes().len(),
                    tables.join(", ")
                )
            }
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
            Self::Question(fault) => {
                write!(
                    formatter,
                    "a function asked what is no question of its store: {fault}"
                )
            }
        }
    }
}

impl Error for TurnError {}

impl Ending for TurnError {
    fn stop(&self) -> Option<Stop> {
        match self {
            Self::File(fault) => fault.stop(),
            Self::Corrupt(error) => Some(Stop::Corrupt(error.clone())),
            Self::Refused(_)
            | Self::ActRefused(_)
            | Self::Forgets(_)
            | Self::NothingNew(_)
            | Self::LacksIds { .. }
            | Self::LacksDraws { .. }
            | Self::Question(_) => None,
        }
    }
}

// Why a write to a keyed table ended with nothing written, unless its file says that this is not known.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WriteError {
    File(FileFault),
    // An entry it was to add stands there already: which of its writes that was, and nothing of the key.
    Taken { write: usize },
}

impl fmt::Display for WriteError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::File(fault) => write!(formatter, "{fault}"),
            Self::Taken { write } => {
                write!(formatter, "the key of write {write} is taken already")
            }
        }
    }
}

impl Error for WriteError {}

impl Ending for WriteError {
    fn stop(&self) -> Option<Stop> {
        match self {
            Self::File(fault) => fault.stop(),
            Self::Taken { .. } => None,
        }
    }
}

// What stopped the calls to a file, which are answered nothing more until it is opened anew.
#[derive(Clone, Debug, PartialEq)]
pub enum Stop {
    // It holds bytes that no build wrote.
    Damaged(FileFault),
    // A commit failed, and only the next opening tells whether it was written.
    Unsettled(FileFault),
    // The store in it holds a body no call goes on past and nobody else holds.
    Corrupt(BodyError),
    // Two turns panicked, one after the other.
    Panicked,
}

impl fmt::Display for Stop {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Damaged(fault) | Self::Unsettled(fault) => write!(formatter, "{fault}"),
            Self::Corrupt(error) => write!(formatter, "the store is corrupt: {error}"),
            Self::Panicked => formatter.write_str("two turns panicked, one after the other"),
        }
    }
}

// Why a call was not answered. Nothing was written, but for the one end that says it does not know.
#[derive(Clone, Debug, PartialEq)]
pub enum CallError<Failure> {
    // The file did not open. Unless it is damaged a later call opens it again.
    Open(OpenError),
    // This call's own turn, or its reading, ended so.
    Failed(Failure),
    // This call's commit failed, and whether it was written is not known. No call is taken after it: what the file shows once it is opened again is what stands.
    Unsettled(FileFault),
    // An earlier call met what stops every one after it, and this one was not begun.
    Stopped(Stop),
}

impl<Failure: fmt::Display> fmt::Display for CallError<Failure> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Open(error) => write!(formatter, "the file did not open: {error}"),
            Self::Failed(failure) => write!(formatter, "{failure}"),
            Self::Unsettled(fault) => write!(formatter, "{fault}"),
            Self::Stopped(stop) => write!(formatter, "no call is taken any more: {stop}"),
        }
    }
}

impl<Failure: Error> Error for CallError<Failure> {}

#[cfg(test)]
mod tests {
    use sync_replica::errors::{Malformed, MalformedReason};

    use super::*;

    #[test]
    fn a_call_that_met_damage_or_a_corrupt_store_stops_those_after_it_and_no_other_does() {
        let damaged = FileFault::Damaged { code: 11 };
        let full = FileFault::Full { code: 13 };
        let stopped = [
            FileFault::Mistyped.stop(),
            OpenError::File(damaged.clone()).stop(),
            TurnError::File(damaged.clone()).stop(),
            WriteError::File(damaged.clone()).stop(),
        ];
        let refused = Refusal::Malformed(Malformed::new(MalformedReason::Clock));
        let goes_on = [
            OpenError::File(full.clone()).stop(),
            OpenError::Unmade.stop(),
            TurnError::File(full.clone()).stop(),
            TurnError::Refused(refused).stop(),
            WriteError::File(full).stop(),
            WriteError::Taken { write: 0 }.stop(),
        ];

        let mistyped = Stop::Damaged(FileFault::Mistyped);
        let damaged = Stop::Damaged(damaged);
        assert_eq!(
            stopped,
            [mistyped, damaged.clone(), damaged.clone(), damaged].map(Some)
        );
        assert_eq!(goes_on, [None, None, None, None, None, None]);
    }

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
            reported(ffi::SQLITE_LOCKED),
            reported(ffi::SQLITE_IOERR_FSYNC),
            FileFault::new(mistyped),
        ];
        let told = faults.each_ref().map(|fault| format!("{fault} · {fault:?}"));

        assert_eq!(
            told,
            [
                "the file has no room (SQLite's 13) · Full { code: 13 }",
                "the file is damaged (SQLite's 26) · Damaged { code: 26 }",
                "the file is damaged (SQLite's 779) · Damaged { code: 779 }",
                "another connection holds the file (SQLite's 517) · Busy { code: 517 }",
                "another connection holds the file (SQLite's 6) · Busy { code: 6 }",
                "the file failed (SQLite's 1034) · Failed { code: 1034 }",
                "the file is damaged: a value is not of its column's type · Mistyped",
            ]
        );
    }
}

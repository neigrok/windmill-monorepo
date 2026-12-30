use std::error::Error;
use std::{fmt, io};

use sync_core::errors::{JsonError, RegistryError};
use sync_replica::errors::Refusal;
use sync_replica_sqlite::errors::{CallError, FileFault, OpenError, Stop, TurnError, WriteError};

// Why there is no such day. It never holds the text it was read from, which may be a person's words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DayError {
    Form,
    Absent,
    BeyondCalendar,
}

impl fmt::Display for DayError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let reason = match self {
            DayError::Form => "a day is written as 2026-01-31, and this text is not",
            DayError::Absent => "the calendar from 0001-01-01 to 9999-12-31 has no such day",
            DayError::BeyondCalendar => "the day lies outside 0001-01-01 to 9999-12-31",
        };

        formatter.write_str(reason)
    }
}

impl Error for DayError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZoneError {
    TablesUnread,
    Unknown,
}

impl fmt::Display for ZoneError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let reason = match self {
            ZoneError::TablesUnread => "no zone tables could be read where the host says they lie",
            ZoneError::Unknown => "the zone tables hold no zone of this name",
        };

        formatter.write_str(reason)
    }
}

impl Error for ZoneError {}

// Where a write stands that was not answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteEnd {
    NotWritten,
    // Only the store, asked again, tells.
    NotKnown,
}

// Why a product's store did not answer. None of what it says quotes a person.
#[derive(Clone, Debug, PartialEq)]
pub enum StoreError {
    // The registry built into the app is none: a mistake of the build.
    RegistryText(JsonError),
    Registry(RegistryError),
    // The copy of the store's guard could not be read or kept.
    Guard(io::ErrorKind),
    // The store's own folder could not be made or moved.
    Folder(io::ErrorKind),
    // The store was not opened, or not started once it was: no call of a product was begun.
    Start(CallError<TurnError>),
    Call(CallError<TurnError>),
    // A service said something over its socket that nobody can read. What it was is not kept.
    LiveMessage,
    // Of a plain table beside the products' stores.
    Table(CallError<WriteError>),
}

impl From<OpenError> for StoreError {
    fn from(error: OpenError) -> Self {
        StoreError::Table(CallError::Open(error))
    }
}

impl From<CallError<WriteError>> for StoreError {
    fn from(error: CallError<WriteError>) -> Self {
        StoreError::Table(error)
    }
}

impl From<CallError<FileFault>> for StoreError {
    fn from(error: CallError<FileFault>) -> Self {
        StoreError::Table(match error {
            CallError::Open(error) => CallError::Open(error),
            CallError::Failed(fault) => CallError::Failed(WriteError::File(fault)),
            CallError::Unsettled(fault) => CallError::Unsettled(fault),
            CallError::Stopped(stop) => CallError::Stopped(stop),
        })
    }
}

impl StoreError {
    // The word a report names the failure by, which we wrote, and SQLite's own code where it gave one.
    pub fn told(&self) -> (&'static str, Option<i32>) {
        match self {
            StoreError::RegistryText(_) | StoreError::Registry(_) => ("store.registry", None),
            StoreError::Guard(_) => ("store.guard", None),
            StoreError::Folder(_) => ("store.folder", None),
            StoreError::LiveMessage => ("sync.live_unreadable", None),
            StoreError::Start(error) | StoreError::Call(error) => match error {
                CallError::Open(error) => StoreError::told_of_opening(error),
                CallError::Failed(error) => StoreError::told_of_turn(error),
                CallError::Unsettled(fault) => StoreError::told_of_file(fault),
                CallError::Stopped(stop) => StoreError::told_of_stop(stop),
            },
            StoreError::Table(error) => match error {
                CallError::Open(error) => StoreError::told_of_opening(error),
                CallError::Failed(WriteError::File(fault)) | CallError::Unsettled(fault) => {
                    StoreError::told_of_file(fault)
                }
                CallError::Failed(WriteError::Taken { .. }) => ("store.taken", None),
                CallError::Stopped(stop) => StoreError::told_of_stop(stop),
            },
        }
    }

    // Where the write stands that ended so. A start writes too, and nothing of the product's.
    pub fn write_end(&self) -> WriteEnd {
        match self {
            StoreError::RegistryText(_)
            | StoreError::Registry(_)
            | StoreError::Guard(_)
            | StoreError::Folder(_)
            | StoreError::Start(_)
            | StoreError::LiveMessage
            | StoreError::Table(
                CallError::Open(_) | CallError::Failed(_) | CallError::Stopped(_),
            ) => WriteEnd::NotWritten,
            StoreError::Table(CallError::Unsettled(_)) => WriteEnd::NotKnown,
            StoreError::Call(error) => match error {
                CallError::Unsettled(_) => WriteEnd::NotKnown,
                CallError::Open(_) | CallError::Failed(_) | CallError::Stopped(_) => {
                    WriteEnd::NotWritten
                }
            },
        }
    }

    // Whether what was written is at fault, and not the store: it would fail so each time, and another write would not.
    pub fn is_of_the_write(&self) -> bool {
        match self {
            StoreError::Call(CallError::Failed(error)) => match error {
                TurnError::Refused(Refusal::Malformed(_))
                | TurnError::ActRefused(_)
                | TurnError::Question(_) => true,
                TurnError::Refused(
                    Refusal::StoreNotEmpty { .. }
                    | Refusal::NotWritable
                    | Refusal::ReplicaChanged
                    | Refusal::SignedIn
                    | Refusal::SignedOut
                    | Refusal::SignOutOpen
                    | Refusal::SignOutEnded
                    | Refusal::NotDormant
                    | Refusal::DeviceRowsDiffer
                    | Refusal::Misanswered(_)
                    | Refusal::UnreadAnswer,
                )
                | TurnError::File(_)
                | TurnError::Corrupt(_)
                | TurnError::Forgets(_)
                | TurnError::NothingNew(_)
                | TurnError::LacksIds { .. }
                | TurnError::LacksDraws { .. } => false,
            },
            StoreError::Call(
                CallError::Open(_) | CallError::Unsettled(_) | CallError::Stopped(_),
            )
            | StoreError::RegistryText(_)
            | StoreError::Registry(_)
            | StoreError::Guard(_)
            | StoreError::Folder(_)
            | StoreError::Start(_)
            | StoreError::LiveMessage
            | StoreError::Table(_) => false,
        }
    }

    // Whether the file itself is broken: another try meets the same, and neither room, nor time, nor a newer app mends it. A key no build is known to have written may be a newer one's.
    pub fn is_of_damage(&self) -> bool {
        let fault = match self {
            StoreError::Start(error) | StoreError::Call(error) => match error {
                CallError::Open(OpenError::File(fault))
                | CallError::Failed(TurnError::File(fault))
                | CallError::Unsettled(fault)
                | CallError::Stopped(Stop::Damaged(fault)) => Some(fault),
                CallError::Open(_) | CallError::Failed(_) | CallError::Stopped(_) => None,
            },
            StoreError::Table(error) => match error {
                CallError::Open(OpenError::File(fault))
                | CallError::Failed(WriteError::File(fault))
                | CallError::Unsettled(fault)
                | CallError::Stopped(Stop::Damaged(fault)) => Some(fault),
                CallError::Open(_) | CallError::Failed(_) | CallError::Stopped(_) => None,
            },
            StoreError::RegistryText(_)
            | StoreError::Registry(_)
            | StoreError::Guard(_)
            | StoreError::Folder(_)
            | StoreError::LiveMessage => None,
        };

        fault.is_some_and(|fault| match fault {
            FileFault::Damaged { .. } | FileFault::Mistyped => true,
            FileFault::Full { .. }
            | FileFault::Busy { .. }
            | FileFault::Failed { .. }
            | FileFault::Unsettled { .. }
            | FileFault::Key(_)
            | FileFault::Answer(_) => false,
        })
    }

    // Whether we are to hear of it. A full disk is the person's to clear, and what stopped a store was told by the call that met it.
    pub fn is_reported(&self) -> bool {
        match self {
            StoreError::RegistryText(_) | StoreError::Registry(_) | StoreError::LiveMessage => true,
            StoreError::Guard(kind) | StoreError::Folder(kind) => {
                *kind != io::ErrorKind::StorageFull
            }
            StoreError::Start(error) | StoreError::Call(error) => match error {
                CallError::Open(OpenError::File(fault))
                | CallError::Failed(TurnError::File(fault))
                | CallError::Unsettled(fault) => !StoreError::is_full(fault),
                CallError::Open(
                    OpenError::Unmade
                    | OpenError::Foreign { .. }
                    | OpenError::Layout { .. }
                    | OpenError::Setting { .. },
                )
                | CallError::Failed(
                    TurnError::Refused(_)
                    | TurnError::ActRefused(_)
                    | TurnError::Corrupt(_)
                    | TurnError::Forgets(_)
                    | TurnError::NothingNew(_)
                    | TurnError::LacksIds { .. }
                    | TurnError::LacksDraws { .. }
                    | TurnError::Question(_),
                ) => true,
                CallError::Stopped(_) => false,
            },
            StoreError::Table(error) => match error {
                CallError::Open(OpenError::File(fault))
                | CallError::Failed(WriteError::File(fault))
                | CallError::Unsettled(fault) => !StoreError::is_full(fault),
                CallError::Open(
                    OpenError::Unmade
                    | OpenError::Foreign { .. }
                    | OpenError::Layout { .. }
                    | OpenError::Setting { .. },
                )
                | CallError::Failed(WriteError::Taken { .. }) => true,
                CallError::Stopped(_) => false,
            },
        }
    }

    fn is_full(fault: &FileFault) -> bool {
        match fault {
            FileFault::Full { .. } => true,
            FileFault::Damaged { .. }
            | FileFault::Busy { .. }
            | FileFault::Failed { .. }
            | FileFault::Unsettled { .. }
            | FileFault::Mistyped
            | FileFault::Key(_)
            | FileFault::Answer(_) => false,
        }
    }

    fn told_of_stop(stop: &Stop) -> (&'static str, Option<i32>) {
        match stop {
            Stop::Damaged(fault) | Stop::Unsettled(fault) => StoreError::told_of_file(fault),
            Stop::Corrupt(_) => ("store.corrupt", None),
            Stop::Panicked => ("store.panicked", None),
        }
    }

    fn told_of_opening(error: &OpenError) -> (&'static str, Option<i32>) {
        match error {
            OpenError::File(fault) => StoreError::told_of_file(fault),
            OpenError::Unmade => ("store.gone", None),
            OpenError::Foreign { .. } => ("store.foreign", None),
            OpenError::Layout { .. } => ("store.layout", None),
            OpenError::Setting { .. } => ("store.setting", None),
        }
    }

    fn told_of_turn(error: &TurnError) -> (&'static str, Option<i32>) {
        match error {
            TurnError::File(fault) => StoreError::told_of_file(fault),
            TurnError::Refused(_) | TurnError::ActRefused(_) => ("store.refused", None),
            TurnError::Corrupt(_) => ("store.corrupt", None),
            TurnError::Forgets(_) => ("store.undecodable", None),
            TurnError::NothingNew(_) => ("store.nothing_new", None),
            TurnError::LacksIds { .. } | TurnError::LacksDraws { .. } => ("store.no_random", None),
            TurnError::Question(_) => ("store.question", None),
        }
    }

    fn told_of_file(fault: &FileFault) -> (&'static str, Option<i32>) {
        match fault {
            FileFault::Full { code } => ("store.full", Some(*code)),
            FileFault::Damaged { code } => ("store.damaged", Some(*code)),
            FileFault::Busy { code } => ("store.busy", Some(*code)),
            FileFault::Failed { code } => ("store.failed", Some(*code)),
            FileFault::Unsettled { code } => ("store.unsettled", Some(*code)),
            FileFault::Mistyped | FileFault::Key(_) => ("store.damaged", None),
            FileFault::Answer(_) => ("store.answer", None),
        }
    }
}

impl fmt::Display for StoreError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StoreError::RegistryText(error) => {
                write!(formatter, "the app's registry is not JSON: {error}")
            }
            StoreError::Registry(error) => write!(formatter, "the app's registry is none: {error}"),
            StoreError::Guard(kind) => {
                write!(formatter, "the copy of the store's guard failed: {kind}")
            }
            StoreError::Folder(kind) => write!(formatter, "the store's folder failed: {kind}"),
            StoreError::Start(error) => write!(formatter, "the store did not start: {error}"),
            StoreError::Call(error) => write!(formatter, "{error}"),
            StoreError::LiveMessage => write!(
                formatter,
                "the service said over its socket what nobody can read"
            ),
            StoreError::Table(error) => write!(formatter, "the table did not answer: {error}"),
        }
    }
}

impl Error for StoreError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_disk_and_a_store_that_had_stopped_are_not_reported() {
        let full = FileFault::Full { code: 13 };
        let damaged = FileFault::Damaged { code: 11 };
        let is_reported = [
            StoreError::Guard(io::ErrorKind::StorageFull),
            StoreError::Start(CallError::Open(OpenError::File(full.clone()))),
            StoreError::Call(CallError::Failed(TurnError::File(full))),
            StoreError::Call(CallError::Stopped(Stop::Damaged(damaged.clone()))),
            StoreError::Call(CallError::Failed(TurnError::File(damaged))),
            StoreError::Guard(io::ErrorKind::PermissionDenied),
        ]
        .map(|error| error.is_reported());

        assert_eq!(is_reported, [false, false, false, false, true, true]);
    }

    #[test]
    fn only_a_broken_file_is_damage() {
        let opened = |fault: FileFault| StoreError::Start(CallError::Open(OpenError::File(fault)));
        let newer = OpenError::Layout { found: 9, reads: 1 };
        let damaged = Stop::Damaged(FileFault::Damaged { code: 11 });

        let is_of_damage = [
            opened(FileFault::Damaged { code: 26 }),
            opened(FileFault::Mistyped),
            StoreError::Table(CallError::Open(OpenError::File(FileFault::Damaged {
                code: 26,
            }))),
            StoreError::Call(CallError::Stopped(damaged)),
            opened(FileFault::Full { code: 13 }),
            opened(FileFault::Busy { code: 5 }),
            opened(FileFault::Failed { code: 10 }),
            StoreError::Start(CallError::Open(newer)),
            StoreError::Folder(io::ErrorKind::PermissionDenied),
        ]
        .map(|error| error.is_of_damage());

        assert_eq!(
            is_of_damage,
            [true, true, true, true, false, false, false, false, false]
        );
    }

    // The start is a turn of the store's own, and the write that waited for it was not begun.
    #[test]
    fn a_write_that_waited_for_a_start_with_no_known_end_was_not_written() {
        let unsettled = FileFault::Unsettled { code: 1034 };
        let started = StoreError::Start(CallError::Unsettled(unsettled.clone()));
        let called = StoreError::Call(CallError::Unsettled(unsettled));

        assert_eq!(started.write_end(), WriteEnd::NotWritten);
        assert_eq!(called.write_end(), WriteEnd::NotKnown);
    }
}

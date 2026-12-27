use std::error::Error;
use std::{fmt, io};

use sync_core::errors::{JsonError, RegistryError};
use sync_replica_sqlite::errors::{CallError, FileFault, OpenError, Stop, TurnError};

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

// Why a product's store did not answer. None of what it says quotes a person.
#[derive(Clone, Debug, PartialEq)]
pub enum StoreError {
    // The registry built into the app is none: a mistake of the build.
    RegistryText(JsonError),
    Registry(RegistryError),
    // The copy of the store's guard could not be read or kept.
    Guard(io::ErrorKind),
    Call(CallError<TurnError>),
}

impl StoreError {
    // The word a report names the failure by, which we wrote, and SQLite's own code where it gave one.
    pub fn told(&self) -> (&'static str, Option<i32>) {
        match self {
            StoreError::RegistryText(_) | StoreError::Registry(_) => ("store.registry", None),
            StoreError::Guard(_) => ("store.guard", None),
            StoreError::Call(CallError::Open(error)) => match error {
                OpenError::File(fault) => StoreError::told_of_file(fault),
                OpenError::Unmade => ("store.gone", None),
                OpenError::Foreign { .. } => ("store.foreign", None),
                OpenError::Layout { .. } => ("store.layout", None),
                OpenError::Setting { .. } => ("store.setting", None),
            },
            StoreError::Call(CallError::Failed(error)) => match error {
                TurnError::File(fault) => StoreError::told_of_file(fault),
                TurnError::Refused(_) => ("store.refused", None),
                TurnError::Corrupt(_) => ("store.corrupt", None),
                TurnError::NothingNew(_) => ("store.nothing_new", None),
                TurnError::LacksIds { .. } | TurnError::LacksDraws { .. } => {
                    ("store.no_random", None)
                }
                TurnError::Question(_) => ("store.question", None),
            },
            StoreError::Call(CallError::Unsettled(fault)) => StoreError::told_of_file(fault),
            StoreError::Call(CallError::Stopped(stop)) => match stop {
                Stop::Damaged(fault) | Stop::Unsettled(fault) => StoreError::told_of_file(fault),
                Stop::Corrupt(_) => ("store.corrupt", None),
                Stop::Panicked => ("store.panicked", None),
            },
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

impl From<CallError<TurnError>> for StoreError {
    fn from(error: CallError<TurnError>) -> Self {
        StoreError::Call(error)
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
            StoreError::Call(error) => write!(formatter, "{error}"),
        }
    }
}

impl Error for StoreError {}

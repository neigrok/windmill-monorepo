use std::error::Error;
use std::fmt;

use sqlx::error::ErrorKind;

// How the database failed, by its SQLSTATE alone: its own message may quote a row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StoreFault {
    // It may answer the next time: no connection was free or could be opened, or one broke off.
    Unreachable,
    Refused { sqlstate: Option<String> },
    // A value outside the set this service knows.
    Unread { column: &'static str },
}

impl From<sqlx::Error> for StoreFault {
    #[allow(clippy::wildcard_enum_match_arm)]
    fn from(error: sqlx::Error) -> Self {
        match error {
            sqlx::Error::Io(_)
            | sqlx::Error::Tls(_)
            | sqlx::Error::PoolTimedOut
            | sqlx::Error::PoolClosed
            | sqlx::Error::WorkerCrashed => Self::Unreachable,
            other => Self::Refused {
                sqlstate: other
                    .as_database_error()
                    .and_then(|error| error.code())
                    .map(|code| code.into_owned()),
            },
        }
    }
}

impl fmt::Display for StoreFault {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreachable => formatter.write_str("the database could not be reached"),
            Self::Refused {
                sqlstate: Some(sqlstate),
            } => write!(formatter, "the database refused with SQLSTATE {sqlstate}"),
            Self::Refused { sqlstate: None } => {
                formatter.write_str("the database's answer could not be read")
            }
            Self::Unread { column } => write!(
                formatter,
                "{column} holds a value this service does not know"
            ),
        }
    }
}

impl Error for StoreFault {}

// A row that an action loaded, or took to be free, and another write reached first. The action loads and decides again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OptimisticLockingError {
    table: &'static str,
}

impl OptimisticLockingError {
    pub fn new(table: &'static str) -> Self {
        Self { table }
    }
}

impl fmt::Display for OptimisticLockingError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "another write reached a row of {} first",
            self.table
        )
    }
}

impl Error for OptimisticLockingError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SaveError {
    Moved(OptimisticLockingError),
    Store(StoreFault),
}

impl SaveError {
    // A key another write took, or a row it pointed at that is gone, is a lost race like a version that moved.
    pub fn new(table: &'static str, error: sqlx::Error) -> Self {
        let lost = error.as_database_error().is_some_and(|error| {
            matches!(
                error.kind(),
                ErrorKind::UniqueViolation | ErrorKind::ForeignKeyViolation
            )
        });
        if lost {
            return Self::Moved(OptimisticLockingError::new(table));
        }

        Self::Store(StoreFault::from(error))
    }

    // One row is written, or the version it was loaded at stands no more.
    pub fn unless_one(table: &'static str, written: u64) -> Result<(), Self> {
        if written == 1 {
            return Ok(());
        }

        Err(Self::Moved(OptimisticLockingError::new(table)))
    }
}

impl From<sqlx::Error> for SaveError {
    fn from(error: sqlx::Error) -> Self {
        Self::Store(StoreFault::from(error))
    }
}

impl fmt::Display for SaveError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Moved(moved) => write!(formatter, "{moved}"),
            Self::Store(fault) => write!(formatter, "{fault}"),
        }
    }
}

impl Error for SaveError {}

use std::error::Error;
use std::ffi::OsString;
use std::fmt;
use std::io;
use std::path::PathBuf;
use std::time::Duration;

use sync_core::errors::{
    AccountNameError, CompositionError, IdError, JoinError, JsonError, RecordError, RegistryError,
    StampError,
};
use sync_postgres::errors::MigrateError;
use sync_probe::errors::ProbeError;
use sync_server::errors::{ActionFault, BindingError, StoreFault};

use crate::names::{CorpusPath, EntryName};

#[derive(Clone, Debug, PartialEq)]
pub enum CorpusError {
    Unreadable {
        path: PathBuf,
        kind: io::ErrorKind,
    },
    NotUtf8Name {
        directory: PathBuf,
        name: OsString,
    },
    NotJson {
        path: CorpusPath,
        error: JsonError,
    },
    NotJsonLine {
        path: CorpusPath,
        line: usize,
        error: JsonError,
    },
    MalformedFile {
        path: CorpusPath,
        reason: &'static str,
    },
    MalformedRoleRow {
        line: usize,
        row: String,
    },
    MalformedVector {
        path: CorpusPath,
        index: usize,
        field: &'static str,
    },
    RepeatedVector {
        path: CorpusPath,
        name: EntryName,
    },
    MalformedInput {
        path: CorpusPath,
        vector: EntryName,
        reason: &'static str,
    },
    MalformedLine {
        path: CorpusPath,
        line: usize,
        reason: &'static str,
    },
    RefusedRegistry {
        path: CorpusPath,
        vector: EntryName,
        error: RegistryError,
    },
    RefusedRecord {
        path: CorpusPath,
        vector: EntryName,
        error: RecordError,
    },
    RefusedJoin {
        path: CorpusPath,
        vector: EntryName,
        error: JoinError,
    },
    AnswerNotJson {
        path: CorpusPath,
        vector: EntryName,
        error: JsonError,
    },
    RegistryNotJson {
        path: PathBuf,
        error: JsonError,
    },
    RegistryRefused {
        path: PathBuf,
        error: RegistryError,
    },
    CompositionRefused {
        directory: PathBuf,
        error: CompositionError,
    },
    ConnectionHeld {
        open: u32,
        idle: usize,
        waited: Duration,
    },
}

impl fmt::Display for CorpusError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreadable { path, kind } => {
                write!(formatter, "cannot read {}: {kind}", path.display())
            }
            Self::NotUtf8Name { directory, name } => {
                write!(
                    formatter,
                    "the name {name:?} in {} is not UTF-8",
                    directory.display()
                )
            }
            Self::NotJson { path, error } => {
                write!(formatter, "{} is not JSON: {error}", path.as_str())
            }
            Self::NotJsonLine { path, line, error } => {
                write!(
                    formatter,
                    "{} line {line} is not JSON: {error}",
                    path.as_str()
                )
            }
            Self::MalformedFile { path, reason } => {
                write!(formatter, "{} {reason}", path.as_str())
            }
            Self::MalformedRoleRow { line, row } => {
                write!(
                    formatter,
                    "README.md line {line} is no row of the role table: {row}"
                )
            }
            Self::MalformedVector { path, index, field } => {
                write!(
                    formatter,
                    "{}: vector {index} lacks its {field}",
                    path.as_str()
                )
            }
            Self::RepeatedVector { path, name } => {
                write!(
                    formatter,
                    "{}: the vector name {:?} repeats",
                    path.as_str(),
                    name.as_str()
                )
            }
            Self::MalformedInput {
                path,
                vector,
                reason,
            } => {
                write!(
                    formatter,
                    "{}: vector {:?}: {reason}",
                    path.as_str(),
                    vector.as_str()
                )
            }
            Self::MalformedLine { path, line, reason } => {
                write!(formatter, "{} line {line}: {reason}", path.as_str())
            }
            Self::RefusedRegistry {
                path,
                vector,
                error,
            } => {
                write!(
                    formatter,
                    "{}: vector {:?}: its registry is refused: {error}",
                    path.as_str(),
                    vector.as_str()
                )
            }
            Self::RefusedRecord {
                path,
                vector,
                error,
            } => {
                write!(
                    formatter,
                    "{}: vector {:?}: its record is refused: {error}",
                    path.as_str(),
                    vector.as_str()
                )
            }
            Self::RefusedJoin {
                path,
                vector,
                error,
            } => {
                write!(
                    formatter,
                    "{}: vector {:?}: its join is refused: {error}",
                    path.as_str(),
                    vector.as_str()
                )
            }
            Self::AnswerNotJson {
                path,
                vector,
                error,
            } => {
                write!(
                    formatter,
                    "{}: vector {:?}: the answer it encodes reads back as no JSON: {error}",
                    path.as_str(),
                    vector.as_str()
                )
            }
            Self::RegistryNotJson { path, error } => {
                write!(
                    formatter,
                    "the registry {} is not JSON: {error}",
                    path.display()
                )
            }
            Self::RegistryRefused { path, error } => {
                write!(
                    formatter,
                    "the registry {} is refused: {error}",
                    path.display()
                )
            }
            Self::CompositionRefused { directory, error } => {
                write!(
                    formatter,
                    "the composition in {} is refused: {error}",
                    directory.display()
                )
            }
            Self::ConnectionHeld { open, idle, waited } => {
                write!(
                    formatter,
                    "{idle} of {open} connections are idle after {waited:?}: some work still holds the others"
                )
            }
        }
    }
}

impl Error for CorpusError {}

// Why budgets.json does not say what an operation costs.
#[derive(Clone, Debug, PartialEq)]
pub enum BudgetError {
    NotJson(JsonError),
    Malformed(&'static str),
    Unserved {
        operation: String,
        file: CorpusPath,
        entry: EntryName,
    },
}

impl fmt::Display for BudgetError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotJson(error) => write!(formatter, "budgets.json is not JSON: {error}"),
            Self::Malformed(section) => {
                write!(formatter, "budgets.json holds no readable {section}")
            }
            Self::Unserved {
                operation,
                file,
                entry,
            } => {
                write!(
                    formatter,
                    "budgets.json measures {operation:?} at {:?}, which no store serves from {}",
                    entry.as_str(),
                    file.as_str()
                )
            }
        }
    }
}

impl Error for BudgetError {}

// Why the reference server's process did not start.
#[derive(Clone, Debug, PartialEq)]
pub enum OracleError {
    Unstarted {
        program: &'static str,
        kind: io::ErrorKind,
    },
}

impl fmt::Display for OracleError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unstarted { program, kind } => {
                write!(
                    formatter,
                    "the reference server's {program} did not start: {kind}"
                )
            }
        }
    }
}

impl Error for OracleError {}

// Why a server gave a step no answer, or failed its own check once a seed's steps were done: which server,
// and the reason in its words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerFault {
    server: &'static str,
    reason: String,
}

impl ServerFault {
    pub fn new(server: &'static str, reason: &str) -> Self {
        Self {
            server,
            reason: reason.to_string(),
        }
    }

    pub fn server(&self) -> &'static str {
        self.server
    }

    pub fn reason(&self) -> &str {
        &self.reason
    }
}

impl fmt::Display for ServerFault {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "the {} {}", self.server, self.reason)
    }
}

impl Error for ServerFault {}

// Why a latency was not measured.
#[derive(Debug)]
pub enum LatencyError {
    Probe(ProbeError),
    Id(IdError),
    AccountName(AccountNameError),
    Json(JsonError),
    Record(RecordError),
    Stamp(StampError),
    Binding(BindingError),
    Store(StoreFault),
    Migrate(MigrateError),
    Action(ActionFault),
    Database(sqlx::Error),
    Undeclared(&'static str),
    Unopened(&'static str),
    Unexpected {
        scenario: &'static str,
        answer: String,
    },
    PastBudget {
        scenario: &'static str,
        scaled_p99: Duration,
        limit: Duration,
        budget: Duration,
        p99: Duration,
        reference: Duration,
        pinned_reference: Duration,
    },
    PastPin {
        scenario: &'static str,
        scaled_p99: Duration,
        limit: Duration,
        pinned_p99: Duration,
        p99: Duration,
        reference: Duration,
        pinned_reference: Duration,
    },
}

impl fmt::Display for LatencyError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Probe(error) => write!(formatter, "the probe is not bound: {error}"),
            Self::Id(error) => write!(formatter, "an id is refused: {error}"),
            Self::AccountName(error) => write!(formatter, "a name is refused: {error}"),
            Self::Json(error) => write!(formatter, "a text is not JSON: {error}"),
            Self::Record(error) => write!(formatter, "a row is refused: {error}"),
            Self::Stamp(error) => write!(formatter, "a clock is refused: {error}"),
            Self::Binding(error) => write!(formatter, "the engine is not built: {error}"),
            Self::Store(error) => write!(formatter, "the store failed: {error}"),
            Self::Migrate(error) => write!(formatter, "the store is not migrated: {error}"),
            Self::Action(error) => write!(formatter, "a request failed: {error}"),
            Self::Database(error) => write!(formatter, "the database failed: {error}"),
            Self::Undeclared(name) => write!(formatter, "the probe declares no type {name}"),
            Self::Unopened(reason) => write!(formatter, "a live socket did not open: {reason}"),
            Self::Unexpected { scenario, answer } => {
                write!(formatter, "{scenario} answered otherwise: {answer}")
            }
            Self::PastBudget {
                scenario,
                scaled_p99,
                limit,
                budget,
                p99,
                reference,
                pinned_reference,
            } => write!(
                formatter,
                "{scenario} takes {scaled_p99:.1?} at p99 on the pins' machine, past {limit:.1?} for its budget \
                 of {budget:.1?} (here {p99:.1?}, with its reference work at {reference:.1?} here and \
                 {pinned_reference:.1?} there)"
            ),
            Self::PastPin {
                scenario,
                scaled_p99,
                limit,
                pinned_p99,
                p99,
                reference,
                pinned_reference,
            } => write!(
                formatter,
                "{scenario} takes {scaled_p99:.1?} at p99 on the pins' machine, past {limit:.1?} for its pinned \
                 {pinned_p99:.1?} (here {p99:.1?}, with its reference work at {reference:.1?} here and \
                 {pinned_reference:.1?} there)"
            ),
        }
    }
}

impl Error for LatencyError {}

impl From<ProbeError> for LatencyError {
    fn from(error: ProbeError) -> Self {
        Self::Probe(error)
    }
}

impl From<IdError> for LatencyError {
    fn from(error: IdError) -> Self {
        Self::Id(error)
    }
}

impl From<AccountNameError> for LatencyError {
    fn from(error: AccountNameError) -> Self {
        Self::AccountName(error)
    }
}

impl From<JsonError> for LatencyError {
    fn from(error: JsonError) -> Self {
        Self::Json(error)
    }
}

impl From<RecordError> for LatencyError {
    fn from(error: RecordError) -> Self {
        Self::Record(error)
    }
}

impl From<StampError> for LatencyError {
    fn from(error: StampError) -> Self {
        Self::Stamp(error)
    }
}

impl From<BindingError> for LatencyError {
    fn from(error: BindingError) -> Self {
        Self::Binding(error)
    }
}

impl From<StoreFault> for LatencyError {
    fn from(error: StoreFault) -> Self {
        Self::Store(error)
    }
}

impl From<MigrateError> for LatencyError {
    fn from(error: MigrateError) -> Self {
        Self::Migrate(error)
    }
}

impl From<ActionFault> for LatencyError {
    fn from(error: ActionFault) -> Self {
        Self::Action(error)
    }
}

impl From<sqlx::Error> for LatencyError {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error)
    }
}

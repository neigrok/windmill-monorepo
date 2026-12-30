use std::error::Error;
use std::ffi::OsString;
use std::fmt;
use std::io;
use std::path::PathBuf;
use std::time::Duration;

use sync_core::errors::{
    AccountNameError, IdError, JoinError, JsonError, RecordError, RegistryError, StampError,
};
use sync_core::jcs::Canonical;
use sync_postgres::errors::MigrateError;
use sync_probe::errors::ProbeError;
use sync_replica::errors::{AnswerError, BodyError, FrameFault, NothingNew, Refusal};
use sync_server::errors::{ActionFault, BindingError, EpochError, StoreFault};

use crate::latency::rounds::{Absence, Role};
use crate::names::{CorpusPath, EntryName};
use crate::replica::shown::Place;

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
    ConnectionHeld {
        open: u32,
        idle: usize,
        waited: Duration,
    },
    HostFailed {
        path: CorpusPath,
        vector: EntryName,
        error: HostError,
    },
    // A step moved what its change does not name as it must: the step by its place among the vector's, and each thing that moved.
    ChangeUnnamed {
        path: CorpusPath,
        vector: EntryName,
        step: usize,
        moved: Vec<Place>,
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
            Self::ConnectionHeld { open, idle, waited } => {
                write!(
                    formatter,
                    "{idle} of {open} connections are idle after {waited:?}: some work still holds the others"
                )
            }
            Self::HostFailed {
                path,
                vector,
                error,
            } => {
                write!(
                    formatter,
                    "{}: vector {:?}: its host failed: {error}",
                    path.as_str(),
                    vector.as_str()
                )
            }
            Self::ChangeUnnamed {
                path,
                vector,
                step,
                moved,
            } => {
                let moved: Vec<String> = moved.iter().map(Place::to_string).collect();
                write!(
                    formatter,
                    "{}: vector {:?}: step {step} moved what its change does not name as it must: {}",
                    path.as_str(),
                    vector.as_str(),
                    moved.join(", ")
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

// Why a server gave a step no answer, or failed its own check after a seed: which server, and its reason.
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

// Why a host of the replica ended a call with nothing written and nothing answered.
#[derive(Clone, Debug, PartialEq)]
pub enum HostError {
    Refused(Refusal),
    // The scopes the replica has to forget before the call is made again, as the arguments of the request that forgets them.
    Forgets(Canonical),
    Corrupt(BodyError),
    NothingNew(NothingNew),
    // Every row is in and the call lacks ids its host mints, by their kinds: the host that mints none hands the call back to whoever made it.
    LacksIds {
        call: &'static str,
        kinds: Vec<String>,
    },
    // Every row is in and the call lacks random bytes, at least so many: the host that draws none hands the call back to whoever made it.
    LacksDraws {
        call: &'static str,
        draws: usize,
    },
    // A segment of the act a query was read through is refused by a rule of the device, in the act's own answer.
    ActRefused(Canonical),
    // The store handed back a record its selection could not have found: the store's bug, and never a decision's to read past.
    Answer(AnswerError),
    // A call's arguments are not what the request or the query of its name reads: the place, and for a device no store can hold, why.
    Arguments(FrameFault),
    // What a host of the door is answered, in the door's words: of a refusal its code and, of a malformed gesture, why and at which of its changes; of a corrupt store no more than its table.
    DoorRefused {
        code: Box<str>,
        reason: Option<Box<str>>,
        change: Option<usize>,
        segment: Option<usize>,
    },
    DoorCorrupt {
        table: String,
    },
    // The door could not read the frames its host handed it: the frame, the word of its fault and, of a fault of shape, its place.
    DoorUnreadable {
        frame: usize,
        fault: String,
        place: Option<String>,
    },
    // The host could not read the frames the door answered, at this place of them.
    OutcomeUnread {
        place: &'static str,
    },
}

impl fmt::Display for HostError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused(refusal) => write!(formatter, "the replica refused: {refusal}"),
            Self::Forgets(unread) => {
                write!(
                    formatter,
                    "scopes are to be forgotten first: {}",
                    unread.as_str()
                )
            }
            Self::Corrupt(error) => write!(formatter, "the store is corrupt: {error}"),
            Self::NothingNew(error) => write!(formatter, "{error}"),
            Self::LacksIds { call, kinds } => write!(
                formatter,
                "`{call}` lacks ids its host mints: {}",
                kinds.join(", ")
            ),
            Self::LacksDraws { call, draws } => write!(
                formatter,
                "`{call}` lacks random bytes its host draws: {draws} or more"
            ),
            Self::ActRefused(refused) => {
                write!(formatter, "the act so far is refused: {}", refused.as_str())
            }
            Self::Answer(error) => write!(formatter, "the store answered wrongly: {error}"),
            Self::Arguments(fault) => {
                write!(
                    formatter,
                    "the call's arguments are not what its name reads: {fault:?}"
                )
            }
            Self::DoorRefused {
                code,
                reason,
                change,
                segment,
            } => {
                write!(formatter, "the door refused: {code}")?;
                if let Some(reason) = reason {
                    write!(formatter, ", {reason}")?;
                }
                if let Some(change) = change {
                    write!(formatter, " at its change {change}")?;
                }
                if let Some(segment) = segment {
                    write!(formatter, " of its segment {segment}")?;
                }
                Ok(())
            }
            Self::DoorCorrupt { table } => {
                write!(formatter, "the door found the store corrupt in {table}")
            }
            Self::DoorUnreadable {
                frame,
                fault,
                place,
            } => {
                write!(
                    formatter,
                    "the door could not read frame {frame} of its call: {fault}"
                )?;
                if let Some(place) = place {
                    write!(formatter, " at `{place}`")?;
                }
                Ok(())
            }
            Self::OutcomeUnread { place } => {
                write!(formatter, "the door's outcome cannot be read at `{place}`")
            }
        }
    }
}

impl Error for HostError {}

impl From<NothingNew> for HostError {
    fn from(error: NothingNew) -> Self {
        Self::NothingNew(error)
    }
}

// Why a scratch database was not made, or which one was made and is left behind.
#[derive(Debug)]
pub enum ScratchError {
    Unset(&'static str),
    Unparsed {
        variable: &'static str,
        error: sqlx::Error,
    },
    Uncreated {
        database: String,
        error: sqlx::Error,
    },
    Undropped {
        database: String,
        error: sqlx::Error,
    },
}

impl fmt::Display for ScratchError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unset(variable) => write!(
                formatter,
                "{variable} is not set: it names the database that scratch databases are made beside"
            ),
            Self::Unparsed { variable, error } => {
                write!(formatter, "{variable} is not a PostgreSQL URL: {error}")
            }
            Self::Uncreated { database, error } => {
                write!(
                    formatter,
                    "the scratch database {database} was not created: {error}"
                )
            }
            Self::Undropped { database, error } => {
                write!(
                    formatter,
                    "the scratch database {database} was not dropped: {error}"
                )
            }
        }
    }
}

impl Error for ScratchError {}

// Why a latency was not measured.
#[derive(Debug)]
pub enum LatencyError {
    Probe(ProbeError),
    Id(IdError),
    AccountName(AccountNameError),
    Json(JsonError),
    Record(RecordError),
    Stamp(StampError),
    Epoch(EpochError),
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
    Scratch(ScratchError),
    Usage(String),
    Unasked(String),
    UnknownScenario(&'static str),
    Process(io::Error),
    Unspawned {
        binary: PathBuf,
        error: io::Error,
    },
    Worker {
        binary: PathBuf,
        scenario: &'static str,
        said: String,
    },
    PastBudget {
        scenario: &'static str,
        p99: Duration,
        limit: Duration,
        budget: Duration,
    },
    PastRival {
        scenario: &'static str,
        rival: Role,
        commit: String,
        median_ratio: f64,
        limit: f64,
        rounds: usize,
    },
    AbsentRival {
        scenario: &'static str,
        rival: Role,
        commit: String,
        absence: Absence,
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
            Self::Epoch(error) => write!(formatter, "a scenario's epoch is refused: {error}"),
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
            Self::Scratch(error) => write!(formatter, "{error}"),
            Self::Usage(arguments) => write!(
                formatter,
                "latencies takes `--reference`; `--base <commit> <latencies>` and `--anchor <commit> <latencies>`, either or both or neither; or `--worker <scenario>`; not `{arguments}`"
            ),
            Self::Unasked(line) => {
                write!(formatter, "a worker is asked for a `round`, not `{line}`")
            }
            Self::UnknownScenario(scenario) => {
                write!(
                    formatter,
                    "this build of latencies has no scenario {scenario}"
                )
            }
            Self::Process(error) => write!(formatter, "a worker's process failed: {error}"),
            Self::Unspawned { binary, error } => {
                write!(formatter, "{} did not start: {error}", binary.display())
            }
            Self::Worker {
                binary,
                scenario,
                said,
            } => write!(
                formatter,
                "{} failed at {scenario}: {said}",
                binary.display()
            ),
            Self::PastBudget {
                scenario,
                p99,
                limit,
                budget,
            } => write!(
                formatter,
                "{scenario} takes {p99:.1?} at p99, past {limit:.1?} for its budget of {budget:.1?}"
            ),
            Self::PastRival {
                scenario,
                rival,
                commit,
                median_ratio,
                limit,
                rounds,
            } => write!(
                formatter,
                "{scenario} takes {median_ratio:.2} times the {} {commit}'s p99 in the median of {rounds} paired rounds, past {limit}",
                rival.name()
            ),
            Self::AbsentRival {
                scenario,
                rival,
                commit,
                absence,
            } => write!(
                formatter,
                "{scenario}: the {} {commit} runs none of its rounds, as {}; only a base may run none, and a change that adds or renames a scenario or changes the worker protocol moves the anchor to itself",
                rival.name(),
                absence.reason()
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

impl From<EpochError> for LatencyError {
    fn from(error: EpochError) -> Self {
        Self::Epoch(error)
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

impl From<io::Error> for LatencyError {
    fn from(error: io::Error) -> Self {
        Self::Process(error)
    }
}

impl From<ScratchError> for LatencyError {
    fn from(error: ScratchError) -> Self {
        Self::Scratch(error)
    }
}

impl From<sqlx::Error> for LatencyError {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error)
    }
}

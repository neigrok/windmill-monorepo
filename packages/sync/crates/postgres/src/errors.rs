use std::error::Error;
use std::fmt::{self, Write as _};
use std::io;
use std::path::PathBuf;
use std::process::ExitCode;
use std::str::Utf8Error;

use sqlx::postgres::PgDatabaseError;
use sync_core::digest::{Digest, RowHash};
use sync_core::errors::{
    AccountNameError, CanonicalError, DigestError, IdError, JsonError, RegistryError,
};
use sync_core::id::AccountId;
use sync_core::limits::{LOCK_TIMEOUT, TOOL_FINDINGS};
use sync_core::seq::Seq;
use sync_server::errors::{
    AdapterReport, EpochError, FaultCause, OpenError, StoreFault, TransientCause,
};
use sync_server::ports::store::Epoch;
use tokio::time::error::Elapsed;

use crate::columns::Column;
use crate::rows::RowMark;
use crate::visibility::StaleVisibility;

pub const ADAPTER: &str = "postgres";

// A PostgreSQL failure in the engine's classes, which product storage maps its failures through.
pub fn store_fault(error: sqlx::Error) -> StoreFault {
    let report = AdapterReport::new(ADAPTER, &error.to_string());

    match error {
        sqlx::Error::Database(database) => {
            let code = database.code().unwrap_or_default();
            let report = match code.as_ref() {
                // The message of a data exception quotes the value it refused, which may be a person's.
                class_22 if class_22.starts_with("22") => AdapterReport::new(ADAPTER, class_22),
                _ => AdapterReport::new(ADAPTER, &format!("{code} {}", database.message())),
            };
            match code.as_ref() {
                "40001" => StoreFault::Transient(TransientCause::Serialization(report)),
                "40P01" => StoreFault::Transient(TransientCause::Deadlock(report)),
                "55P03" => StoreFault::Transient(TransientCause::LockTimeout(report)),
                "57P01" | "57P02" | "57P03" => {
                    StoreFault::Transient(TransientCause::Shutdown(report))
                }
                "53300" | "25P03" | "57P05" => {
                    StoreFault::Transient(TransientCause::Connection(report))
                }
                class_08 if class_08.starts_with("08") => {
                    StoreFault::Transient(TransientCause::Connection(report))
                }
                class_53 if class_53.starts_with("53") => {
                    StoreFault::Transient(TransientCause::Resources(report))
                }
                "57014" => StoreFault::Fault(FaultCause::StatementTimeout(report)),
                _ => StoreFault::Fault(FaultCause::Adapter(report)),
            }
        }
        sqlx::Error::Io(_) | sqlx::Error::Tls(_) | sqlx::Error::WorkerCrashed => {
            StoreFault::Transient(TransientCause::Connection(report))
        }
        sqlx::Error::PoolTimedOut => StoreFault::Transient(TransientCause::Pool(report)),
        sqlx::Error::PoolClosed => StoreFault::Transient(TransientCause::Shutdown(report)),
        sqlx::Error::Configuration(_)
        | sqlx::Error::InvalidArgument(_)
        | sqlx::Error::Protocol(_)
        | sqlx::Error::RowNotFound
        | sqlx::Error::TypeNotFound { .. }
        | sqlx::Error::ColumnIndexOutOfBounds { .. }
        | sqlx::Error::ColumnNotFound(_)
        | sqlx::Error::ColumnDecode { .. }
        | sqlx::Error::Encode(_)
        | sqlx::Error::Decode(_)
        | sqlx::Error::AnyDriverError(_)
        | sqlx::Error::Migrate(_)
        | sqlx::Error::InvalidSavePointStatement
        | sqlx::Error::BeginFailed
        | sqlx::Error::ConfigFile(_) => StoreFault::Fault(FaultCause::Adapter(report)),
        _ => StoreFault::Fault(FaultCause::Adapter(report)),
    }
}

// As `store_fault`, for a statement that only waits on locks: each wait is bounded, so its timeout is the total's.
pub fn lock_fault(error: sqlx::Error) -> StoreFault {
    match store_fault(error) {
        StoreFault::Fault(FaultCause::StatementTimeout(report)) => {
            StoreFault::Transient(TransientCause::LockTimeout(report))
        }
        fault @ (StoreFault::Transient(_) | StoreFault::Fault(_)) => fault,
    }
}

// A write's BEGIN that failed: refused by an epoch other than `held` or none, by the account's mark or fence, or faulted.
pub fn open_error(error: sqlx::Error, held: &Epoch) -> OpenError {
    let sqlx::Error::Database(database) = &error else {
        return OpenError::Store(store_fault(error));
    };
    match database.code().as_deref() {
        Some("SYE01") => return OpenError::Erased,
        Some("SYE04") => return OpenError::Fenced,
        Some("SYE02") => {
            let detail =
                database.try_downcast_ref::<PgDatabaseError>().and_then(PgDatabaseError::detail);
            let stored = match Column::new("sync.meta.epoch").epoch(detail.unwrap_or_default()) {
                Ok(stored) => stored,
                Err(error) => return OpenError::Store(StoreFault::from(error)),
            };
            let changed = TransientCause::EpochChanged {
                held: held.clone(),
                stored,
            };
            return OpenError::Store(StoreFault::Transient(changed));
        }
        Some("SYE03") => {
            let report = AdapterReport::new(
                ADAPTER,
                "sync.meta holds no row, so the store holds no epoch",
            );
            return OpenError::Store(StoreFault::Fault(FaultCause::Adapter(report)));
        }
        Some(_) | None => {}
    }

    OpenError::Store(store_fault(error))
}

// A session that did not answer within LOCK_TIMEOUT: its connection is taken for lost.
pub fn silence_fault(_: Elapsed) -> StoreFault {
    let silence = format!("no answer within {} ms", LOCK_TIMEOUT.as_millis());
    let report = AdapterReport::new(ADAPTER, &silence);
    StoreFault::Transient(TransientCause::Connection(report))
}

// A stored value no write of this store puts in its column: a product's content told by its kind, the rest as it is.
#[derive(Debug)]
pub enum ColumnError {
    UndeclaredType {
        column: &'static str,
        type_name: String,
    },
    UndeclaredField {
        column: &'static str,
        type_name: String,
        field: String,
    },
    Id {
        column: &'static str,
        error: IdError,
    },
    Name {
        column: &'static str,
        error: AccountNameError,
    },
    Epoch {
        column: &'static str,
        error: EpochError,
    },
    Json {
        column: &'static str,
        error: JsonError,
    },
    Canonical {
        column: &'static str,
        error: CanonicalError,
    },
    Utf8 {
        column: &'static str,
        error: Utf8Error,
    },
    Digest {
        column: &'static str,
        error: DigestError,
    },
    Unproven {
        column: &'static str,
        found: RowHash,
        kept: RowHash,
    },
    Unexpected {
        column: &'static str,
        found: String,
        expected: &'static str,
    },
    Unnamed {
        column: &'static str,
        found: String,
        named: String,
        by: NamedBy,
    },
}

// What decides a head column its key does not hold: the key, or for a tree's governor its owner and the registry.
#[derive(Debug)]
pub enum NamedBy {
    Key,
    Owner(AccountId),
    Registry,
}

impl fmt::Display for ColumnError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UndeclaredType { column, type_name } => write!(
                formatter,
                "{column} holds {type_name:?}, a type the registry does not declare"
            ),
            Self::UndeclaredField {
                column,
                type_name,
                field,
            } => write!(
                formatter,
                "{column} holds {field:?}, a field {type_name} does not declare"
            ),
            Self::Id { column, error } => write!(formatter, "{column} holds no id: {error}"),
            Self::Name { column, error } => {
                write!(formatter, "{column} holds no account name: {error}")
            }
            Self::Epoch { column, error } => write!(formatter, "{column} holds no epoch: {error}"),
            Self::Json { column, error } => write!(formatter, "{column} holds no JSON: {error}"),
            Self::Canonical { column, error } => write!(formatter, "{column} holds {error}"),
            Self::Utf8 { column, error } => write!(formatter, "{column} holds no UTF-8: {error}"),
            Self::Digest { column, error } => {
                write!(formatter, "{column} holds no digest: {error}")
            }
            Self::Unproven {
                column,
                found,
                kept,
            } => write!(
                formatter,
                "{column} holds a text that is not the one its hash was kept for: it hashes to \
                 {found}, not {kept}"
            ),
            Self::Unexpected {
                column,
                found,
                expected,
            } => write!(formatter, "{column} holds {found}, not {expected}"),
            Self::Unnamed {
                column,
                found,
                named,
                by,
            } => match by {
                NamedBy::Key => write!(
                    formatter,
                    "{column} holds {found}, where its key names {named}"
                ),
                NamedBy::Owner(owner) => write!(
                    formatter,
                    "{column} holds {found}, where its owner {} makes it {named}",
                    owner.as_str()
                ),
                NamedBy::Registry => write!(
                    formatter,
                    "{column} holds {found}, where the registry's governor makes it {named}"
                ),
            },
        }
    }
}

impl Error for ColumnError {}

impl From<ColumnError> for StoreFault {
    fn from(error: ColumnError) -> Self {
        StoreFault::adapter(ADAPTER, &error)
    }
}

// A value of a product's own table that the product does not read back: the column, and what may be told of the value.
#[derive(Debug, PartialEq, Eq)]
pub struct UnreadColumn {
    product: &'static str,
    column: &'static str,
    held: String,
}

impl UnreadColumn {
    // By its length alone: a fault's text reaches the log and Sentry, and the value may be a person's words.
    pub fn new(product: &'static str, column: &'static str, value: &[u8]) -> Self {
        Self {
            product,
            column,
            held: format!("{} bytes", value.len()),
        }
    }

    // With the value quoted: a closed set's name, an id or a count of the product's own, never what a person gave.
    pub fn quoted(product: &'static str, column: &'static str, value: &str) -> Self {
        Self {
            product,
            column,
            held: format!("{value:?}"),
        }
    }
}

impl fmt::Display for UnreadColumn {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{} holds {}, which {} does not read",
            self.column, self.held, self.product
        )
    }
}

impl Error for UnreadColumn {}

impl From<UnreadColumn> for StoreFault {
    fn from(error: UnreadColumn) -> Self {
        StoreFault::adapter(error.product, &error)
    }
}

// A text of the store's or of an import's in a line an operator reads: escaped, and cut past MAX_CHARS.
pub struct Excerpt<'t> {
    text: &'t str,
}

impl<'t> Excerpt<'t> {
    pub const MAX_CHARS: usize = 400;

    pub fn new(text: &'t str) -> Self {
        Self { text }
    }
}

impl fmt::Display for Excerpt<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (at, character) in self.text.chars().enumerate() {
            if at == Self::MAX_CHARS {
                return write!(formatter, "... ({} bytes)", self.text.len());
            }

            // A quote reads as itself: an id is JSON, and a fault quotes what it names.
            match character {
                '"' | '\'' | '\\' => formatter.write_char(character)?,
                _ => write!(formatter, "{}", character.escape_debug())?,
            }
        }
        Ok(())
    }
}

// Why a service does not serve a store, worded from what holds it and from its rules on record.
#[derive(Debug, PartialEq)]
pub enum ServeError {
    Store(StoreFault),
    Maintained,
    OtherRulesServed,
    StaleVisibility(Vec<StaleVisibility>),
}

impl fmt::Display for ServeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Store(fault) => write!(formatter, "{fault}"),
            Self::Maintained => write!(
                formatter,
                "a tool has the store to itself; a service serves it once that ends"
            ),
            Self::OtherRulesServed => write!(
                formatter,
                "another service serves the store by other visibility rules than this registry's; \
                 this one serves it once that stops"
            ),
            Self::StaleVisibility(stale) => {
                let stale: Vec<String> = stale.iter().map(StaleVisibility::to_string).collect();
                write!(
                    formatter,
                    "the store's visible flags follow other rules than this registry's, until \
                     sync-visibility rebuild has run: {}",
                    stale.join("; ")
                )
            }
        }
    }
}

impl Error for ServeError {}

impl From<StoreFault> for ServeError {
    fn from(fault: StoreFault) -> Self {
        Self::Store(fault)
    }
}

// Why a tool did not do its work, or how far it came.
#[derive(Debug, PartialEq)]
pub enum ToolError {
    Store(StoreFault),
    Claimed,
    OtherEpoch { expected: Epoch, stored: Epoch },
    Differs { found: usize },
    Unreadable { found: usize },
}

impl fmt::Display for ToolError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Store(fault) => write!(formatter, "{fault}"),
            Self::Claimed => write!(
                formatter,
                "a service or another tool has the store; this one runs while neither does"
            ),
            Self::OtherEpoch { expected, stored } => write!(
                formatter,
                "the store's epoch is {}, not the {} expected; nothing is changed",
                Excerpt::new(stored.as_str()),
                Excerpt::new(expected.as_str())
            ),
            Self::Differs { found } => write!(
                formatter,
                "the store is not as the engine would have left it: {found} findings"
            ),
            Self::Unreadable { found } => write!(
                formatter,
                "{found} rows cannot be read, and each keeps the flag it had"
            ),
        }
    }
}

impl Error for ToolError {}

impl From<StoreFault> for ToolError {
    fn from(fault: StoreFault) -> Self {
        Self::Store(fault)
    }
}

// Why a tool's command ended otherwise than it was asked to.
#[derive(Debug)]
pub enum CommandError {
    Usage(&'static str),
    Epoch(EpochError),
    NoDatabase,
    NotADatabase,
    RegistryUnreadable { path: PathBuf, kind: io::ErrorKind },
    RegistryNotJson { path: PathBuf, error: JsonError },
    RegistryRefused { path: PathBuf, error: RegistryError },
    Runtime(io::Error),
    Tool(ToolError),
}

impl CommandError {
    // 1 where the tool ran and says no, 2 where it did not run to its end.
    pub fn exit_code(&self) -> ExitCode {
        match self {
            Self::Tool(
                ToolError::Claimed
                | ToolError::OtherEpoch { .. }
                | ToolError::Differs { .. }
                | ToolError::Unreadable { .. },
            ) => ExitCode::from(1),
            Self::Usage(_)
            | Self::Epoch(_)
            | Self::NoDatabase
            | Self::NotADatabase
            | Self::RegistryUnreadable { .. }
            | Self::RegistryNotJson { .. }
            | Self::RegistryRefused { .. }
            | Self::Runtime(_)
            | Self::Tool(ToolError::Store(_)) => ExitCode::from(2),
        }
    }
}

impl fmt::Display for CommandError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Usage(usage) => write!(formatter, "{usage}"),
            Self::Epoch(error) => write!(formatter, "--expect names no epoch: {error}"),
            Self::NoDatabase => write!(formatter, "DATABASE_URL is not set"),
            Self::NotADatabase => write!(formatter, "DATABASE_URL holds no PostgreSQL address"),
            Self::RegistryUnreadable { path, kind } => {
                write!(formatter, "{} cannot be read: {kind}", path.display())
            }
            Self::RegistryNotJson { path, error } => {
                write!(formatter, "{} is not JSON: {error}", path.display())
            }
            Self::RegistryRefused { path, error } => {
                write!(formatter, "{} is no registry: {error}", path.display())
            }
            Self::Runtime(error) => write!(formatter, "no runtime to run on: {error}"),
            Self::Tool(error) => write!(formatter, "{error}"),
        }
    }
}

impl Error for CommandError {}

impl From<ToolError> for CommandError {
    fn from(error: ToolError) -> Self {
        Self::Tool(error)
    }
}

// What a tool finds wrong in a store: the first TOOL_FINDINGS of it, and how much there is in all.
#[derive(Debug, Default, PartialEq)]
pub struct StoreFindings {
    kept: Vec<StoreFinding>,
    found: usize,
}

impl StoreFindings {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, finding: StoreFinding) {
        self.found += 1;
        if self.kept.len() < TOOL_FINDINGS {
            self.kept.push(finding);
        }
    }

    pub fn found(&self) -> usize {
        self.found
    }

    pub fn kept(&self) -> &[StoreFinding] {
        &self.kept
    }
}

// A line for each, as its tool prints them.
impl fmt::Display for StoreFindings {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for finding in &self.kept {
            writeln!(formatter, "{finding}")?;
        }

        let more = self.found - self.kept.len();
        if more > 0 {
            writeln!(formatter, "and {more} more")?;
        }
        Ok(())
    }
}

// A finding, named as the operator looks it up: a scope by key, a row by type and its id's JCS.
#[derive(Debug, PartialEq)]
pub enum StoreFinding {
    Unreadable {
        scope: String,
        fault: StoreFault,
    },
    Head {
        scope: String,
        difference: HeadDifference,
    },
    Row {
        scope: String,
        mark: RowMark,
        fault: StoredRowFault,
    },
}

impl StoreFinding {
    pub fn scope(&self) -> &str {
        match self {
            Self::Unreadable { scope, .. } | Self::Head { scope, .. } | Self::Row { scope, .. } => {
                scope
            }
        }
    }

    // The row it is about; none for a scope's head or a scope that could not be read.
    pub fn row(&self) -> Option<&RowMark> {
        match self {
            Self::Row { mark, .. } => Some(mark),
            Self::Unreadable { .. } | Self::Head { .. } => None,
        }
    }

    // What is wrong, as a code that names no value.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Unreadable { .. } => "scope-unreadable",
            Self::Head { difference, .. } => match difference {
                HeadDifference::Digest { .. } => "head-digest",
                HeadDifference::Counter { .. } => "head-counter",
                HeadDifference::Clock { .. } => "head-clock",
                HeadDifference::Open { .. } => "head-open",
            },
            Self::Row { fault, .. } => match fault {
                StoredRowFault::Unreadable(_) => "row-unreadable",
                StoredRowFault::Rewritten => "row-rewritten",
                StoredRowFault::Derived { .. } => "row-derived",
                StoredRowFault::PastHead { .. } => "row-past-head",
            },
        }
    }
}

impl fmt::Display for StoreFinding {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreadable { scope, fault } => {
                let fault = fault.to_string();
                write!(
                    formatter,
                    "{}: {}",
                    Excerpt::new(scope),
                    Excerpt::new(&fault)
                )
            }
            Self::Head { scope, difference } => {
                write!(formatter, "{}: {difference}", Excerpt::new(scope))
            }
            Self::Row { scope, mark, fault } => {
                let id = String::from_utf8_lossy(mark.id());
                write!(
                    formatter,
                    "{} {} {}: {fault}",
                    Excerpt::new(scope),
                    Excerpt::new(mark.type_name()),
                    Excerpt::new(&id)
                )
            }
        }
    }
}

// Where a scope's head says otherwise than the rows under it come to.
#[derive(Debug, PartialEq)]
pub enum HeadDifference {
    Digest {
        told: Digest,
        summed: Digest,
    },
    Counter {
        type_name: Box<str>,
        told: u64,
        alive: u64,
    },
    Clock {
        told: u64,
        stamp: u64,
    },
    Open {
        told: bool,
    },
}

impl fmt::Display for HeadDifference {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Digest { told, summed } => write!(
                formatter,
                "its digest is {told}, its alive rows sum to {summed}"
            ),
            Self::Counter {
                type_name,
                told,
                alive,
            } => write!(
                formatter,
                "its counter of {type_name} is {told}, it holds {alive} alive"
            ),
            Self::Clock { told, stamp } => write!(
                formatter,
                "its clock is {told}, behind the server's stamp at {stamp} it holds"
            ),
            Self::Open { told } => write!(
                formatter,
                "open is {told}, where what it holds makes it {}",
                !told
            ),
        }
    }
}

// Why the engine would not have left a row as it is stored.
#[derive(Debug, PartialEq)]
pub enum StoredRowFault {
    Unreadable(StoreFault),
    Rewritten,
    Derived { column: &'static str },
    PastHead { seq: Seq, head_seq: Seq },
}

impl fmt::Display for StoredRowFault {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreadable(fault) => {
                write!(formatter, "{}", Excerpt::new(&fault.to_string()))
            }
            Self::Rewritten => write!(
                formatter,
                "the engine reads it and would write it otherwise"
            ),
            Self::Derived { column } => {
                write!(formatter, "its {column} is not what its record makes it")
            }
            Self::PastHead { seq, head_seq } => write!(
                formatter,
                "its seq is {}, past its head's {}",
                seq.get(),
                head_seq.get()
            ),
        }
    }
}

// Why a schema's migrations did not run, worded from the ledger and the files this build carries.
#[derive(Debug)]
pub enum MigrateError {
    Store(StoreFault),
    Unknown {
        schema: &'static str,
        version: i64,
    },
    Renamed {
        schema: &'static str,
        version: i64,
        applied: String,
        known: &'static str,
    },
    Claimed {
        schema: &'static str,
        version: i64,
    },
}

impl fmt::Display for MigrateError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Store(fault) => write!(formatter, "{fault}"),
            Self::Unknown { schema, version } => write!(
                formatter,
                "{schema}.migrations records version {version}, which this build does not carry"
            ),
            Self::Renamed {
                schema,
                version,
                applied,
                known,
            } => write!(
                formatter,
                "{schema}.migrations records version {version} as {applied:?}, which this build \
                 carries as {known:?}"
            ),
            Self::Claimed { schema, version } => write!(
                formatter,
                "{schema}.migrations lacks version {version}, and a service or a tool has the store; it \
                 is applied while neither does"
            ),
        }
    }
}

impl Error for MigrateError {}

impl From<StoreFault> for MigrateError {
    fn from(fault: StoreFault) -> Self {
        Self::Store(fault)
    }
}

impl From<sqlx::Error> for MigrateError {
    fn from(error: sqlx::Error) -> Self {
        Self::Store(store_fault(error))
    }
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;
    use std::error::Error;
    use std::fmt;

    use sqlx::error::{DatabaseError, ErrorKind};
    use sync_server::errors::{AdapterReport, StoreFault, TransientCause};

    use super::*;

    // A server's error by its SQLSTATE, as the wire carries it; sqlx builds none outside a session.
    #[derive(Debug)]
    struct ServerError {
        code: &'static str,
        message: &'static str,
    }

    impl fmt::Display for ServerError {
        fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(formatter, "{}", self.message)
        }
    }

    impl Error for ServerError {}

    impl DatabaseError for ServerError {
        fn message(&self) -> &str {
            self.message
        }

        fn code(&self) -> Option<Cow<'_, str>> {
            Some(Cow::Borrowed(self.code))
        }

        fn as_error(&self) -> &(dyn Error + Send + Sync + 'static) {
            self
        }

        fn as_error_mut(&mut self) -> &mut (dyn Error + Send + Sync + 'static) {
            self
        }

        fn into_error(self: Box<Self>) -> Box<dyn Error + Send + Sync + 'static> {
            self
        }

        fn kind(&self) -> ErrorKind {
            ErrorKind::Other
        }
    }

    #[test]
    fn an_unread_column_tells_its_values_length_and_only_a_quoted_one_the_value() {
        let written = UnreadColumn::new("desk", "desk.tasks.note", b"John Doe's note");
        let state = UnreadColumn::quoted("desk", "desk.tasks.state", "Big state");
        let printed = [format!("{written:?}"), format!("{state:?}")];

        let faults = [written, state].map(StoreFault::from);

        let written = "desk.tasks.note holds 15 bytes, which desk does not read";
        let state = r#"desk.tasks.state holds "Big state", which desk does not read"#;
        assert_eq!(
            faults,
            [written, state].map(|told| {
                StoreFault::Fault(FaultCause::Adapter(AdapterReport::new("desk", told)))
            })
        );
        assert_eq!(
            printed,
            [
                r#"UnreadColumn { product: "desk", column: "desk.tasks.note", held: "15 bytes" }"#,
                r#"UnreadColumn { product: "desk", column: "desk.tasks.state", held: "\"Big state\"" }"#,
            ]
        );
    }

    #[test]
    fn a_data_exception_is_told_by_its_code_since_its_message_quotes_the_value() {
        let errors = [
            (
                "22P02",
                r#"invalid input syntax for type bigint: "Had tea.""#,
            ),
            (
                "23505",
                r#"duplicate key value violates unique constraint "tasks""#,
            ),
        ];

        let faults = errors.map(|(code, message)| {
            let error = ServerError { code, message };
            store_fault(sqlx::Error::Database(Box::new(error))).to_string()
        });

        assert_eq!(
            faults,
            [
                "fault: postgres: 22P02",
                r#"fault: postgres: 23505 duplicate key value violates unique constraint "tasks""#,
            ]
        );
    }

    #[test]
    fn a_server_out_of_a_resource_its_sessions_share_is_transient() {
        let errors = [
            ("53200", "out of shared memory"),
            ("53100", "could not extend file: No space left on device"),
        ];

        let faults = errors.map(|(code, message)| {
            store_fault(sqlx::Error::Database(Box::new(ServerError {
                code,
                message,
            })))
        });

        assert_eq!(
            faults.map(|fault| fault.to_string()),
            [
                "transient shortage of a shared resource (postgres: 53200 out of shared memory)",
                "transient shortage of a shared resource (postgres: 53100 could not extend file: No space left on device)",
            ]
        );
    }

    #[test]
    fn a_session_the_server_refuses_or_ends_is_transient() {
        let errors = [
            ("53300", "sorry, too many clients already"),
            ("08006", "connection failure"),
            (
                "25P03",
                "terminating connection due to idle-in-transaction timeout",
            ),
            (
                "57P05",
                "terminating connection due to idle-session timeout",
            ),
            (
                "57P01",
                "terminating connection due to administrator command",
            ),
        ];

        let faults = errors.map(|(code, message)| {
            store_fault(sqlx::Error::Database(Box::new(ServerError {
                code,
                message,
            })))
        });

        let connection = |report: &str| {
            let report = AdapterReport::new("postgres", report);
            StoreFault::Transient(TransientCause::Connection(report))
        };
        let shutdown = AdapterReport::new(
            "postgres",
            "57P01 terminating connection due to administrator command",
        );
        assert_eq!(
            faults,
            [
                connection("53300 sorry, too many clients already"),
                connection("08006 connection failure"),
                connection("25P03 terminating connection due to idle-in-transaction timeout"),
                connection("57P05 terminating connection due to idle-session timeout"),
                StoreFault::Transient(TransientCause::Shutdown(shutdown)),
            ]
        );
    }

    #[test]
    fn a_tool_tells_the_first_hundred_findings_and_how_many_more_there_are() {
        let mut findings = StoreFindings::new();
        for seq in 1..=102 {
            findings.add(StoreFinding::Row {
                scope: "acct:John Doe/probe".into(),
                mark: RowMark::new(1, "card", format!("\"card{seq:04}\"").as_bytes()),
                fault: StoredRowFault::Rewritten,
            });
        }

        let told = findings.to_string();
        let told: Vec<&str> = told.lines().collect();
        assert_eq!((findings.found(), told.len()), (102, 101));
        assert_eq!(
            told[99..],
            [
                r#"acct:John Doe/probe card "card0100": the engine reads it and would write it otherwise"#,
                "and 2 more"
            ]
        );
    }
}

use std::error::Error;
use std::fmt;
use std::str::Utf8Error;

use sync_core::errors::{CanonicalError, DigestError, IdError, JsonError};
use sync_server::errors::{AdapterReport, FaultCause, StoreFault, TransientCause};

pub const ADAPTER: &str = "postgres";

// A PostgreSQL failure in the engine's classes, which product storage maps its failures through.
pub fn store_fault(error: sqlx::Error) -> StoreFault {
    let report = AdapterReport::new(ADAPTER, &error.to_string());

    match error {
        sqlx::Error::Database(database) => {
            let code = database.code().unwrap_or_default();
            let report = AdapterReport::new(ADAPTER, &format!("{code} {}", database.message()));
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

// As `store_fault`, of a statement that does nothing but wait for locks: each wait is under the lock timeout, so a
// statement that ran out of time waited too long in all.
pub fn lock_fault(error: sqlx::Error) -> StoreFault {
    match store_fault(error) {
        StoreFault::Fault(FaultCause::StatementTimeout(report)) => {
            StoreFault::Transient(TransientCause::LockTimeout(report))
        }
        fault @ (StoreFault::Transient(_) | StoreFault::Fault(_)) => fault,
    }
}

// A stored value no write of this store puts in its column, named by the column and what it holds.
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
    Unexpected {
        column: &'static str,
        found: String,
        expected: &'static str,
    },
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
            Self::Json { column, error } => write!(formatter, "{column} holds no JSON: {error}"),
            Self::Canonical { column, error } => write!(formatter, "{column} holds {error}"),
            Self::Utf8 { column, error } => write!(formatter, "{column} holds no UTF-8: {error}"),
            Self::Digest { column, error } => {
                write!(formatter, "{column} holds no digest: {error}")
            }
            Self::Unexpected {
                column,
                found,
                expected,
            } => write!(formatter, "{column} holds {found}, not {expected}"),
        }
    }
}

impl Error for ColumnError {}

impl From<ColumnError> for StoreFault {
    fn from(error: ColumnError) -> Self {
        let report = AdapterReport::new(ADAPTER, &error.to_string());
        StoreFault::Fault(FaultCause::Adapter(report))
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
        }
    }
}

impl Error for MigrateError {}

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

    use super::store_fault;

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
}

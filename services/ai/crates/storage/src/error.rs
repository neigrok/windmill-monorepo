use ai_domain::StaticCode;
use sqlx::migrate::MigrateError;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LedgerError {
    Refused(StaticCode),
    Unavailable(Cause),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Cause {
    Connection,
    Restarting,
    Saturated,
    PoolTimeout,
    StatementTimeout,
    LockTimeout,
    Serialization,
    Deadlock,
    ReadOnly,
    Sqlstate(Sqlstate),
    Decode,
    RowNotFound,
    Protocol,
    Configuration,
    Migration,
    LockNotHeld,
    StaleRoute,
    Invariant,
    Deadline,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Sqlstate([u8; 5]);

impl Sqlstate {
    fn new(code: &str) -> Option<Self> {
        let code: [u8; 5] = code.as_bytes().try_into().ok()?;
        code.iter()
            .all(|byte| byte.is_ascii_digit() || byte.is_ascii_uppercase())
            .then_some(Self(code))
    }

    pub fn as_str(&self) -> &str {
        std::str::from_utf8(&self.0).unwrap_or("other")
    }
}

impl Cause {
    pub fn as_str(&self) -> &str {
        match self {
            Self::Connection => "connection",
            Self::Restarting => "restarting",
            Self::Saturated => "saturated",
            Self::PoolTimeout => "pool_timeout",
            Self::StatementTimeout => "statement_timeout",
            Self::LockTimeout => "lock_timeout",
            Self::Serialization => "serialization",
            Self::Deadlock => "deadlock",
            Self::ReadOnly => "read_only",
            Self::Sqlstate(code) => code.as_str(),
            Self::Decode => "decode",
            Self::RowNotFound => "row_not_found",
            Self::Protocol => "protocol",
            Self::Configuration => "configuration",
            Self::Migration => "migration",
            Self::LockNotHeld => "lock_not_held",
            Self::StaleRoute => "stale_route",
            Self::Invariant => "invariant",
            Self::Deadline => "deadline",
            Self::Other => "other",
        }
    }

    pub fn ends_session(&self) -> bool {
        match self {
            Self::Connection
            | Self::Restarting
            | Self::Saturated
            | Self::PoolTimeout
            | Self::ReadOnly
            | Self::Protocol
            | Self::Configuration
            | Self::Migration
            | Self::LockNotHeld
            | Self::Deadline
            | Self::Other => true,
            Self::StatementTimeout
            | Self::LockTimeout
            | Self::Serialization
            | Self::Deadlock
            | Self::Sqlstate(_)
            | Self::Decode
            | Self::RowNotFound
            | Self::StaleRoute
            | Self::Invariant => false,
        }
    }
}

impl From<Cause> for LedgerError {
    fn from(cause: Cause) -> Self {
        Self::Unavailable(cause)
    }
}

impl From<StaticCode> for LedgerError {
    fn from(code: StaticCode) -> Self {
        match code {
            StaticCode::AccountingUnavailable => Self::Unavailable(Cause::Invariant),
            code => Self::Refused(code),
        }
    }
}

impl From<sqlx::Error> for LedgerError {
    fn from(error: sqlx::Error) -> Self {
        use sqlx::Error;
        Self::Unavailable(match error {
            Error::Io(_) | Error::Tls(_) => Cause::Connection,
            Error::PoolTimedOut => Cause::PoolTimeout,
            Error::Database(error) => match error.code().as_deref() {
                Some("57014") => Cause::StatementTimeout,
                Some("55P03") => Cause::LockTimeout,
                Some("57P01" | "57P02" | "57P03") => Cause::Restarting,
                Some("53300") => Cause::Saturated,
                Some("40001") => Cause::Serialization,
                Some("40P01") => Cause::Deadlock,
                Some("25006") => Cause::ReadOnly,
                Some(code) if code.starts_with("08") => Cause::Connection,
                Some(code) => Sqlstate::new(code).map_or(Cause::Other, Cause::Sqlstate),
                None => Cause::Other,
            },
            Error::RowNotFound => Cause::RowNotFound,
            Error::ColumnNotFound(_)
            | Error::ColumnIndexOutOfBounds { .. }
            | Error::ColumnDecode { .. }
            | Error::Decode(_)
            | Error::TypeNotFound { .. } => Cause::Decode,
            Error::Protocol(_) => Cause::Protocol,
            Error::Configuration(_) => Cause::Configuration,
            _ => Cause::Other,
        })
    }
}

impl From<MigrateError> for LedgerError {
    fn from(error: MigrateError) -> Self {
        match error {
            MigrateError::Execute(error) | MigrateError::ExecuteMigration(error, _) => error.into(),
            _ => Self::Unavailable(Cause::Migration),
        }
    }
}

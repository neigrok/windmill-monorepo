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
    PoolTimeout,
    StatementTimeout,
    Sqlstate([u8; 5]),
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

impl Cause {
    pub fn as_str(&self) -> &str {
        match self {
            Self::Connection => "connection",
            Self::PoolTimeout => "pool_timeout",
            Self::StatementTimeout => "statement_timeout",
            Self::Sqlstate(code) => std::str::from_utf8(code).unwrap_or("other"),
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
            Error::Database(error) => match error.code().as_deref().map(str::as_bytes) {
                Some(b"57014") => Cause::StatementTimeout,
                Some(&[a, b, c, d, e])
                    if [a, b, c, d, e]
                        .iter()
                        .all(|byte| byte.is_ascii_digit() || byte.is_ascii_uppercase()) =>
                {
                    Cause::Sqlstate([a, b, c, d, e])
                }
                _ => Cause::Other,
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

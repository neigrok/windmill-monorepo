use analytics_domain::Sqlstate;
use sqlx::migrate::MigrateError;

// Why the store failed, from a closed set: never the driver's message, which can carry an address or a role's name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StoreError {
    Configuration,
    Connection,
    Timeout,
    Sqlstate(Sqlstate),
    Protocol,
    Decode,
    Migration,
    Other,
}

impl StoreError {
    // Whether what the session did is unknown: the server never answered in time, or the connection broke. A refusal the
    // server answered, or rows this build cannot read, leave the session as it was.
    pub fn leaves_session_unknown(&self) -> bool {
        matches!(
            self,
            Self::Connection | Self::Timeout | Self::Protocol | Self::Other
        )
    }

    pub fn cause(&self) -> &str {
        match self {
            Self::Configuration => "configuration",
            Self::Connection => "connection",
            Self::Timeout => "timeout",
            Self::Sqlstate(code) => code.as_str(),
            Self::Protocol => "protocol",
            Self::Decode => "decode",
            Self::Migration => "migration",
            Self::Other => "other",
        }
    }
}

impl From<sqlx::Error> for StoreError {
    fn from(error: sqlx::Error) -> Self {
        use sqlx::Error;
        match error {
            Error::Configuration(_) | Error::InvalidArgument(_) => Self::Configuration,
            Error::Io(_) | Error::Tls(_) => Self::Connection,
            // A statement the server cancelled, which for the service's sessions is their statement_timeout.
            Error::Database(error) if error.code().as_deref() == Some("57014") => Self::Timeout,
            Error::Database(error) => error
                .code()
                .and_then(|code| Sqlstate::parse(&code))
                .map_or(Self::Other, Self::Sqlstate),
            Error::Protocol(_) => Self::Protocol,
            Error::RowNotFound
            | Error::TypeNotFound { .. }
            | Error::ColumnIndexOutOfBounds { .. }
            | Error::ColumnNotFound(_)
            | Error::ColumnDecode { .. }
            | Error::Decode(_) => Self::Decode,
            Error::Migrate(error) => (*error).into(),
            _ => Self::Other,
        }
    }
}

impl From<MigrateError> for StoreError {
    fn from(error: MigrateError) -> Self {
        match error {
            MigrateError::Execute(error) | MigrateError::ExecuteMigration(error, _) => error.into(),
            _ => Self::Migration,
        }
    }
}

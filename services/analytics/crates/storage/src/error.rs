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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Sqlstate([u8; 5]);

impl Sqlstate {
    fn new(code: &str) -> Option<Self> {
        let code: [u8; 5] = code.as_bytes().try_into().ok()?;
        code.iter()
            .all(|byte| byte.is_ascii_digit() || byte.is_ascii_uppercase())
            .then_some(Self(code))
    }
}

impl StoreError {
    pub fn cause(&self) -> &str {
        match self {
            Self::Configuration => "configuration",
            Self::Connection => "connection",
            Self::Timeout => "timeout",
            Self::Sqlstate(code) => std::str::from_utf8(&code.0).unwrap_or("other"),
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
                .and_then(|code| Sqlstate::new(&code))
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

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::num::{NonZeroU16, NonZeroUsize};
use std::time::Duration;

use axum::http::HeaderValue;
use sentry::types::Dsn;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sync_core::limits::{ByteCount, LOCK_TIMEOUT};
use url::Url;

use crate::errors::ConfigError;

// The environment as the process was given it. A variable set empty counts as unset.
pub struct Variables(BTreeMap<String, String>);

impl Variables {
    pub fn new(variables: BTreeMap<String, String>) -> Self {
        Self(variables)
    }

    pub fn optional(&self, name: &'static str) -> Option<&str> {
        self.0.get(name).map(String::as_str).filter(|value| !value.is_empty())
    }

    pub fn required(&self, name: &'static str) -> Result<&str, ConfigError> {
        self.optional(name).ok_or(ConfigError::Missing(name))
    }

    // A count above 0, or `default` where the variable is unset.
    pub fn count(
        &self,
        name: &'static str,
        default: NonZeroU16,
    ) -> Result<NonZeroU16, ConfigError> {
        let Some(value) = self.optional(name) else {
            return Ok(default);
        };

        value.parse().map_err(|_| ConfigError::NotACount(name))
    }

    // A size in MiB above 0, or `default` where the variable is unset.
    pub fn mebibytes(
        &self,
        name: &'static str,
        default: NonZeroU16,
    ) -> Result<ByteCount, ConfigError> {
        let mebibytes = self.count(name, default)?;
        let bytes = usize::from(mebibytes.get()).checked_mul(1_048_576);

        bytes.map(ByteCount::new).ok_or(ConfigError::NotACount(name))
    }

    pub fn socket_address(
        &self,
        name: &'static str,
        default: &str,
    ) -> Result<SocketAddr, ConfigError> {
        let value = self.optional(name).unwrap_or(default);
        value.parse().map_err(|_| ConfigError::NotASocketAddress(name))
    }
}

// The environment read once as the service starts; the composition root hands each part its own piece.
pub struct Config {
    public_address: SocketAddr,
    internal_address: SocketAddr,
    database: DatabaseConfig,
    doors_held: ByteCount,
    origins: AllowedOrigins,
    platform: PlatformConfig,
    telemetry: TelemetryConfig,
}

impl Config {
    pub const PUBLIC_ADDRESS: &str = "0.0.0.0:8086";
    pub const INTERNAL_ADDRESS: &str = "0.0.0.0:8087";

    // What the doors may hold of bodies and answers at once: 256 MiB to start with (sync-server.md §11).
    pub const DOORS_HELD_MIB: NonZeroU16 = match NonZeroU16::new(256) {
        Some(mebibytes) => mebibytes,
        None => unreachable!(),
    };

    pub fn new(variables: &Variables) -> Result<Self, ConfigError> {
        let public_address =
            variables.socket_address("ROADMAP_PUBLIC_ADDRESS", Self::PUBLIC_ADDRESS)?;
        let internal_address =
            variables.socket_address("ROADMAP_INTERNAL_ADDRESS", Self::INTERNAL_ADDRESS)?;

        let doors_held = variables.mebibytes("ROADMAP_DOORS_HELD_MIB", Self::DOORS_HELD_MIB)?;

        Ok(Self {
            public_address,
            internal_address,
            database: DatabaseConfig::new(variables)?,
            doors_held,
            origins: AllowedOrigins::new(variables)?,
            platform: PlatformConfig::new(variables)?,
            telemetry: TelemetryConfig::new(variables)?,
        })
    }

    pub fn public_address(&self) -> SocketAddr {
        self.public_address
    }

    pub fn internal_address(&self) -> SocketAddr {
        self.internal_address
    }

    pub fn database(&self) -> &DatabaseConfig {
        &self.database
    }

    pub fn doors_held(&self) -> ByteCount {
        self.doors_held
    }

    pub fn origins(&self) -> &AllowedOrigins {
        &self.origins
    }

    pub fn platform(&self) -> &PlatformConfig {
        &self.platform
    }

    pub fn telemetry(&self) -> &TelemetryConfig {
        &self.telemetry
    }
}

// How many connections one of the service's pools holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PoolSize(NonZeroU16);

impl PoolSize {
    pub fn new(connections: NonZeroU16) -> Self {
        Self(connections)
    }

    pub fn get(self) -> u32 {
        u32::from(self.0.get())
    }

    // The engine runs a worker for each connection of its pool, since an admission holds one at a time.
    pub fn workers(self) -> NonZeroUsize {
        NonZeroUsize::from(self.0)
    }
}

// The database and its two pools (sync-server.md §7.5); the store's claim holds a session beside them.
pub struct DatabaseConfig {
    connect: PgConnectOptions,
    engine_connections: PoolSize,
    door_connections: PoolSize,
}

impl DatabaseConfig {
    pub const ENGINE_CONNECTIONS: NonZeroU16 = match NonZeroU16::new(8) {
        Some(connections) => connections,
        None => unreachable!(),
    };
    pub const DOOR_CONNECTIONS: NonZeroU16 = match NonZeroU16::new(4) {
        Some(connections) => connections,
        None => unreachable!(),
    };

    // How long a step waits for a pooled connection before it answers transient: as long as a lock.
    pub const POOL_WAIT: Duration = LOCK_TIMEOUT;

    pub fn new(variables: &Variables) -> Result<Self, ConfigError> {
        let url = variables.required("ROADMAP_DATABASE_URL")?;
        let postgres = url.starts_with("postgres://") || url.starts_with("postgresql://");
        if !postgres {
            return Err(ConfigError::NotADatabaseUrl("ROADMAP_DATABASE_URL"));
        }
        let connect: PgConnectOptions =
            url.parse().map_err(|_| ConfigError::NotADatabaseUrl("ROADMAP_DATABASE_URL"))?;

        let engine = variables.count("ROADMAP_ENGINE_CONNECTIONS", Self::ENGINE_CONNECTIONS)?;
        let doors = variables.count("ROADMAP_DOOR_CONNECTIONS", Self::DOOR_CONNECTIONS)?;

        Ok(Self {
            connect: connect.application_name("windmill-roadmap"),
            engine_connections: PoolSize::new(engine),
            door_connections: PoolSize::new(doors),
        })
    }

    pub fn connect(&self) -> &PgConnectOptions {
        &self.connect
    }

    pub fn engine_connections(&self) -> PoolSize {
        self.engine_connections
    }

    pub fn door_connections(&self) -> PoolSize {
        self.door_connections
    }

    pub fn engine_pool(&self) -> PgPoolOptions {
        PgPoolOptions::new()
            .max_connections(self.engine_connections.get())
            .acquire_timeout(Self::POOL_WAIT)
    }

    pub fn door_pool(&self) -> PgPoolOptions {
        PgPoolOptions::new()
            .max_connections(self.door_connections.get())
            .acquire_timeout(Self::POOL_WAIT)
    }
}

// The app's origin and those WINDMILL_ALLOWED_ORIGINS adds, each as a browser sends it, read as the C++ backend does.
#[derive(Clone)]
pub struct AllowedOrigins(Vec<HeaderValue>);

impl AllowedOrigins {
    pub fn new(variables: &Variables) -> Result<Self, ConfigError> {
        let app = variables.required("WINDMILL_APP_URL")?;
        let added = variables.optional("WINDMILL_ALLOWED_ORIGINS").unwrap_or_default();

        let mut origins = vec![Self::origin("WINDMILL_APP_URL", app)?];
        for named in added.split(',') {
            let named = named.trim_matches(' ').trim_end_matches('/');
            if named.is_empty() {
                continue;
            }
            origins.push(Self::origin("WINDMILL_ALLOWED_ORIGINS", named)?);
        }
        Ok(Self(origins))
    }

    pub fn values(&self) -> &[HeaderValue] {
        &self.0
    }

    // The origin a value names, refused unless it is spelled as a browser spells its own.
    fn origin(variable: &'static str, value: &str) -> Result<HeaderValue, ConfigError> {
        let named = value.trim_end_matches('/');
        let url = Url::parse(named).map_err(|_| ConfigError::NotAnOrigin(variable))?;
        if url.origin().ascii_serialization() != named {
            return Err(ConfigError::NotAnOrigin(variable));
        }

        HeaderValue::from_str(named).map_err(|_| ConfigError::NotAnOrigin(variable))
    }
}

// A secret a request carries, which nothing prints.
#[derive(Clone)]
pub struct Secret(Box<str>);

impl Secret {
    pub fn new(secret: &str) -> Self {
        Self(secret.into())
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

// The C++ backend's internal listener, which owns sessions, and the secret its internal doors take.
pub struct PlatformConfig {
    url: Url,
    secret: Secret,
}

impl PlatformConfig {
    pub fn new(variables: &Variables) -> Result<Self, ConfigError> {
        let named = variables.required("ROADMAP_PLATFORM_URL")?;
        let url =
            Url::parse(named).map_err(|_| ConfigError::NotAPlatformUrl("ROADMAP_PLATFORM_URL"))?;
        let listener = matches!(url.scheme(), "http" | "https")
            && url.has_host()
            && url.path() == "/"
            && url.query().is_none()
            && url.fragment().is_none()
            && url.username().is_empty()
            && url.password().is_none();
        if !listener {
            return Err(ConfigError::NotAPlatformUrl("ROADMAP_PLATFORM_URL"));
        }

        let secret = variables.required("ROADMAP_PLATFORM_SECRET")?;
        Ok(Self {
            url,
            secret: Secret::new(secret),
        })
    }

    pub fn url(&self) -> &Url {
        &self.url
    }

    pub fn secret(&self) -> &Secret {
        &self.secret
    }
}

// Where the service reports: Sentry, where a DSN is set, with the image's release and the deployment's name.
pub struct TelemetryConfig {
    dsn: Option<Dsn>,
    release: Option<String>,
    environment: Option<String>,
}

impl TelemetryConfig {
    pub fn new(variables: &Variables) -> Result<Self, ConfigError> {
        let dsn = variables.optional("SENTRY_DSN").map(str::parse::<Dsn>).transpose();

        Ok(Self {
            dsn: dsn.map_err(|_| ConfigError::NotADsn("SENTRY_DSN"))?,
            release: variables.optional("SENTRY_RELEASE").map(str::to_owned),
            environment: variables.optional("SENTRY_ENVIRONMENT").map(str::to_owned),
        })
    }

    pub fn dsn(&self) -> Option<&Dsn> {
        self.dsn.as_ref()
    }

    pub fn release(&self) -> Option<&str> {
        self.release.as_deref()
    }

    pub fn environment(&self) -> Option<&str> {
        self.environment.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_deployment_is_read_into_the_piece_each_part_takes() {
        let deployment = [
            (
                "ROADMAP_DATABASE_URL",
                "postgresql://roadmap:secret@db:5432/windmill_roadmap",
            ),
            ("ROADMAP_PUBLIC_ADDRESS", "127.0.0.1:9086"),
            ("ROADMAP_ENGINE_CONNECTIONS", "16"),
            ("ROADMAP_DOORS_HELD_MIB", "512"),
            ("WINDMILL_APP_URL", "https://windmill.works/"),
            (
                "WINDMILL_ALLOWED_ORIGINS",
                " https://beta.windmill.works/, ,http://localhost:5173",
            ),
            ("ROADMAP_PLATFORM_URL", "http://server:8081"),
            ("ROADMAP_PLATFORM_SECRET", "Big secret"),
            ("SENTRY_RELEASE", ""),
        ];
        let deployment =
            deployment.iter().map(|(name, value)| (name.to_string(), value.to_string()));

        let config = Config::new(&Variables::new(deployment.collect())).unwrap();

        let database = config.database();
        let addresses =
            [config.public_address(), config.internal_address()].map(|address| address.to_string());
        let origins: Vec<&str> =
            config.origins().values().iter().map(|origin| origin.to_str().unwrap()).collect();
        assert_eq!(addresses, ["127.0.0.1:9086", "0.0.0.0:8087"]);
        assert_eq!(
            [
                database.engine_connections().get(),
                database.door_connections().get()
            ],
            [16, 4]
        );
        assert_eq!(database.connect().get_database(), Some("windmill_roadmap"));
        assert_eq!(
            database.connect().get_application_name(),
            Some("windmill-roadmap")
        );
        assert_eq!(config.doors_held(), ByteCount::new(536_870_912));
        assert_eq!(
            origins,
            [
                "https://windmill.works",
                "https://beta.windmill.works",
                "http://localhost:5173"
            ]
        );
        assert_eq!(config.platform().url().as_str(), "http://server:8081/");
        assert_eq!(config.platform().secret().expose(), "Big secret");
        assert_eq!(config.telemetry().release(), None);
    }

    #[test]
    fn a_variable_the_service_cannot_start_by_is_named_with_what_it_must_hold() {
        let complete = [
            ("ROADMAP_DATABASE_URL", "postgresql://db/windmill_roadmap"),
            ("WINDMILL_APP_URL", "https://windmill.works"),
            ("ROADMAP_PLATFORM_URL", "http://server:8081"),
            ("ROADMAP_PLATFORM_SECRET", "Big secret"),
        ];
        let changes = [
            ("ROADMAP_DATABASE_URL", None),
            ("ROADMAP_DATABASE_URL", Some("mysql://db/windmill_roadmap")),
            ("ROADMAP_ENGINE_CONNECTIONS", Some("0")),
            ("ROADMAP_INTERNAL_ADDRESS", Some("localhost")),
            ("WINDMILL_ALLOWED_ORIGINS", Some("https://Windmill.works")),
            (
                "WINDMILL_ALLOWED_ORIGINS",
                Some("https://windmill.works/app"),
            ),
            ("ROADMAP_PLATFORM_URL", Some("http://server:8081/internal")),
        ];

        let refusals = changes.map(|(name, value)| {
            let mut deployment: BTreeMap<String, String> = complete
                .iter()
                .map(|(name, value)| (name.to_string(), value.to_string()))
                .collect();
            match value {
                Some(value) => deployment.insert(name.to_string(), value.to_string()),
                None => deployment.remove(name),
            };
            Config::new(&Variables::new(deployment)).err().unwrap().to_string()
        });

        assert_eq!(
            refusals,
            [
                "ROADMAP_DATABASE_URL is not set",
                "ROADMAP_DATABASE_URL is not a PostgreSQL URL, such as postgresql://user:password@host:5432/database",
                "ROADMAP_ENGINE_CONNECTIONS is not a whole number above 0",
                "ROADMAP_INTERNAL_ADDRESS is not an address and a port, such as 0.0.0.0:8086",
                "WINDMILL_ALLOWED_ORIGINS names something other than an origin as a browser sends it: a scheme, a \
                 lowercase host and a port at most, such as https://windmill.works",
                "WINDMILL_ALLOWED_ORIGINS names something other than an origin as a browser sends it: a scheme, a \
                 lowercase host and a port at most, such as https://windmill.works",
                "ROADMAP_PLATFORM_URL is not the C++ backend's internal listener as http or https, a host and a \
                 port at most, such as http://server:8081",
            ]
        );
    }
}

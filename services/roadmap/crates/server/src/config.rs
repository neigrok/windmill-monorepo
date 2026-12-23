use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::num::{NonZeroU16, NonZeroUsize};
use std::path::{Path, PathBuf};
use std::time::Duration;

use axum::http::HeaderValue;
use sentry::types::Dsn;
use sha2::{Digest, Sha256};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use subtle::ConstantTimeEq;
use sync_core::limits::{ByteCount, LOCK_TIMEOUT};
use sync_http::allowance::Allowance;
use url::{Host, Url};

use crate::errors::ConfigError;

// The environment as the process was given it: one set empty is unset, one not UTF-8 refused, never altered.
pub struct Variables(BTreeMap<OsString, OsString>);

impl Variables {
    pub fn new(variables: BTreeMap<OsString, OsString>) -> Self {
        Self(variables)
    }

    pub fn optional(&self, name: &'static str) -> Result<Option<&str>, ConfigError> {
        let Some(value) = self.0.get(OsStr::new(name)) else {
            return Ok(None);
        };

        let value = value.to_str().ok_or(ConfigError::NotUnicode(name))?;
        Ok(Some(value).filter(|value| !value.is_empty()))
    }

    pub fn required(&self, name: &'static str) -> Result<&str, ConfigError> {
        self.optional(name)?.ok_or(ConfigError::Missing(name))
    }

    // A count above 0, or `default` where the variable is unset.
    pub fn count(
        &self,
        name: &'static str,
        default: NonZeroU16,
    ) -> Result<NonZeroU16, ConfigError> {
        let Some(value) = self.optional(name)? else {
            return Ok(default);
        };

        value.parse().map_err(|_| ConfigError::NotACount(name))
    }

    pub fn mebibytes(
        &self,
        name: &'static str,
        default: NonZeroU16,
    ) -> Result<ByteCount, ConfigError> {
        let mebibytes = self.count(name, default)?;
        Ok(ByteCount::new(usize::from(mebibytes.get()) * 1_048_576))
    }

    pub fn listen_address(
        &self,
        name: &'static str,
        default: &str,
    ) -> Result<ListenAddress, ConfigError> {
        let value = self.optional(name)?.unwrap_or(default);
        ListenAddress::new(name, value)
    }
}

// Where a listener binds, a host and a port: its host is an IP, or a name on the container's network, resolved as it binds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListenAddress(String);

impl ListenAddress {
    pub fn new(variable: &'static str, value: &str) -> Result<Self, ConfigError> {
        let Some((host, port)) = value.rsplit_once(':') else {
            return Err(ConfigError::NotAListenAddress(variable));
        };
        Host::parse(host).map_err(|_| ConfigError::NotAListenAddress(variable))?;
        port.parse::<u16>().map_err(|_| ConfigError::NotAListenAddress(variable))?;

        Ok(Self(value.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

// What requests hold in memory, one setting in two rooms: what an agent holds is never room its account's phone needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeldRooms {
    doors: ByteCount,
    agents: ByteCount,
}

impl HeldRooms {
    // Requests of one account's agents at once: each may hold a whole roadmap in memory while it is answered.
    pub const ACCOUNT_AGENTS: usize = 4;

    // A quarter: two of the longest answers fit the doors at 256 MiB, and one beside 28 MiB of pushes at 128.
    pub const AGENTS_PART: usize = 4;

    pub fn new(variable: &'static str, held: ByteCount) -> Result<Self, ConfigError> {
        let agents = held.get() / Self::AGENTS_PART;
        let doors = held.get() - agents;
        if doors < Allowance::CLIENT_HELD.get() {
            let least = Allowance::CLIENT_HELD.get() * Self::AGENTS_PART / (Self::AGENTS_PART - 1);
            return Err(ConfigError::HoldsNoWholeAnswer {
                variable,
                least: ByteCount::new(least),
                longest: Allowance::CLIENT_HELD,
            });
        }

        Ok(Self {
            doors: ByteCount::new(doors),
            agents: ByteCount::new(agents),
        })
    }

    // The sync doors' bodies and answers, and the apps' own.
    pub fn doors(self) -> ByteCount {
        self.doors
    }

    pub fn agents(self) -> ByteCount {
        self.agents
    }

    // One account's agents fill half of their room at most, so another account's find the rest.
    pub fn account_agents(self) -> ByteCount {
        ByteCount::new(self.agents.get() / 2)
    }
}

// The environment read once as the service starts; the composition root hands each part its own piece.
pub struct Config {
    public_address: ListenAddress,
    internal_address: ListenAddress,
    internal_secret: Secret,
    database: DatabaseConfig,
    held: HeldRooms,
    origins: AllowedOrigins,
    mcp: McpConfig,
    platform: PlatformConfig,
    telemetry: TelemetryConfig,
    web_root: PathBuf,
}

impl Config {
    pub const PUBLIC_ADDRESS: &str = "0.0.0.0:8086";
    pub const INTERNAL_ADDRESS: &str = "0.0.0.0:8087";
    pub const DOORS_HELD_MIB: NonZeroU16 = match NonZeroU16::new(256) {
        Some(mebibytes) => mebibytes,
        None => unreachable!(),
    };

    pub fn new(variables: &Variables) -> Result<Self, ConfigError> {
        let public_address =
            variables.listen_address("ROADMAP_PUBLIC_ADDRESS", Self::PUBLIC_ADDRESS)?;
        let internal_address =
            variables.listen_address("ROADMAP_INTERNAL_ADDRESS", Self::INTERNAL_ADDRESS)?;
        let internal_secret = Secret::new(variables.required("ROADMAP_INTERNAL_SECRET")?);

        let database = DatabaseConfig::new(variables)?;
        let doors_held = "ROADMAP_DOORS_HELD_MIB";
        let held = variables.mebibytes(doors_held, Self::DOORS_HELD_MIB)?;
        let held = HeldRooms::new(doors_held, held)?;

        let origins = AllowedOrigins::new(variables)?;
        let mcp = McpConfig::new(variables)?;
        let web_root = PathBuf::from(variables.required("WINDMILL_WEB_ROOT")?);

        Ok(Self {
            public_address,
            internal_address,
            internal_secret,
            database,
            held,
            origins,
            mcp,
            platform: PlatformConfig::new(variables)?,
            telemetry: TelemetryConfig::new(variables)?,
            web_root,
        })
    }

    pub fn public_address(&self) -> &ListenAddress {
        &self.public_address
    }

    pub fn internal_address(&self) -> &ListenAddress {
        &self.internal_address
    }

    // What the C++ backend presents as its bearer to every internal door but `/health`.
    pub fn internal_secret(&self) -> &Secret {
        &self.internal_secret
    }

    pub fn database(&self) -> &DatabaseConfig {
        &self.database
    }

    // What exchanges may hold in memory at once, their bodies and answers not yet sent.
    pub fn held(&self) -> HeldRooms {
        self.held
    }

    pub fn origins(&self) -> &AllowedOrigins {
        &self.origins
    }

    pub fn mcp(&self) -> &McpConfig {
        &self.mcp
    }

    pub fn platform(&self) -> &PlatformConfig {
        &self.platform
    }

    pub fn telemetry(&self) -> &TelemetryConfig {
        &self.telemetry
    }

    // The deployed web, mounted read-only, whose shells the pages serve.
    pub fn web_root(&self) -> &Path {
        &self.web_root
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

// The database and its two pools; the store's claim holds a session beside them.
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

// An origin spelled as a browser spells its own, held as its text and as the header value that names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WebOrigin {
    text: String,
    header: HeaderValue,
}

impl WebOrigin {
    // Refused unless the value, its trailing slash aside, is the origin's own serialization.
    pub fn new(variable: &'static str, value: &str) -> Result<Self, ConfigError> {
        let named = value.trim_end_matches('/');
        let url = Url::parse(named).map_err(|_| ConfigError::NotAnOrigin(variable))?;
        if url.origin().ascii_serialization() != named {
            return Err(ConfigError::NotAnOrigin(variable));
        }
        let header =
            HeaderValue::from_str(named).map_err(|_| ConfigError::NotAnOrigin(variable))?;

        Ok(Self {
            text: named.to_owned(),
            header,
        })
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }

    pub fn header(&self) -> &HeaderValue {
        &self.header
    }
}

// The app's origin and those WINDMILL_ALLOWED_ORIGINS adds, each as a browser sends it, read as the C++ backend does.
#[derive(Clone)]
pub struct AllowedOrigins {
    app: WebOrigin,
    values: Vec<HeaderValue>,
}

impl AllowedOrigins {
    pub fn new(variables: &Variables) -> Result<Self, ConfigError> {
        let app = WebOrigin::new("WINDMILL_APP_URL", variables.required("WINDMILL_APP_URL")?)?;
        let added = variables.optional("WINDMILL_ALLOWED_ORIGINS")?.unwrap_or_default();

        let mut values = vec![app.header().clone()];
        for named in added.split(',') {
            let named = named.trim_matches(' ').trim_end_matches('/');
            if named.is_empty() {
                continue;
            }
            values.push(WebOrigin::new("WINDMILL_ALLOWED_ORIGINS", named)?.header().clone());
        }

        Ok(Self { app, values })
    }

    pub fn app(&self) -> &WebOrigin {
        &self.app
    }

    pub fn values(&self) -> &[HeaderValue] {
        &self.values
    }
}

// Which browser origins read MCP's answers: any, where the list names `*`, or those it lists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum McpOrigins {
    Any,
    Listed(Vec<HeaderValue>),
}

// MCP's own deployment: the API that issues its tokens, and its browser origins; its answers link to the app's origin.
#[derive(Clone)]
pub struct McpConfig {
    api_url: WebOrigin,
    origins: McpOrigins,
}

impl McpConfig {
    pub fn new(variables: &Variables) -> Result<Self, ConfigError> {
        let api_url = WebOrigin::new("WINDMILL_API_URL", variables.required("WINDMILL_API_URL")?)?;
        let named = variables.optional("WINDMILL_MCP_ALLOWED_ORIGINS")?.unwrap_or_default();

        let mut listed = Vec::new();
        for origin in named.split(',').map(|origin| origin.trim_matches(' ')) {
            match origin {
                "" => {}
                "*" => {
                    return Ok(Self {
                        api_url,
                        origins: McpOrigins::Any,
                    });
                }
                origin => {
                    let listed_origin = WebOrigin::new("WINDMILL_MCP_ALLOWED_ORIGINS", origin)?;
                    listed.push(listed_origin.header().clone());
                }
            }
        }

        Ok(Self {
            api_url,
            origins: McpOrigins::Listed(listed),
        })
    }

    pub fn api_url(&self) -> &str {
        self.api_url.as_str()
    }

    pub fn origins(&self) -> &McpOrigins {
        &self.origins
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

    // Both SHA-256 digests compared in constant time, so a refusal's timing tells nothing of the secret or its length.
    pub fn admits(&self, presented: &str) -> bool {
        let kept = Sha256::digest(self.0.as_bytes());
        let presented = Sha256::digest(presented.as_bytes());

        kept.as_slice().ct_eq(presented.as_slice()).into()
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
        let dsn = variables.optional("SENTRY_DSN")?.map(str::parse::<Dsn>).transpose();
        let release = variables.optional("SENTRY_RELEASE")?;
        let environment = variables.optional("SENTRY_ENVIRONMENT")?;

        Ok(Self {
            dsn: dsn.map_err(|_| ConfigError::NotADsn("SENTRY_DSN"))?,
            release: release.map(str::to_owned),
            environment: environment.map(str::to_owned),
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
    use std::os::unix::ffi::OsStringExt;

    use super::*;

    #[test]
    fn a_deployment_is_read_into_the_piece_each_part_takes() {
        let deployment = [
            (
                "ROADMAP_DATABASE_URL",
                "postgresql://roadmap:secret@db:5432/windmill_roadmap",
            ),
            ("ROADMAP_PUBLIC_ADDRESS", "[::1]:9086"),
            ("ROADMAP_INTERNAL_ADDRESS", "roadmap-internal:8087"),
            ("ROADMAP_ENGINE_CONNECTIONS", "16"),
            ("ROADMAP_DOORS_HELD_MIB", "128"),
            ("WINDMILL_APP_URL", "https://windmill.works/"),
            ("WINDMILL_API_URL", "https://api.windmill.works/"),
            (
                "WINDMILL_ALLOWED_ORIGINS",
                " https://beta.windmill.works/, ,http://localhost:5173",
            ),
            ("WINDMILL_MCP_ALLOWED_ORIGINS", "https://claude.ai, "),
            ("ROADMAP_PLATFORM_URL", "http://server:8081"),
            ("ROADMAP_PLATFORM_SECRET", "Big secret"),
            ("ROADMAP_INTERNAL_SECRET", "Big internal secret"),
            ("SENTRY_RELEASE", ""),
            ("WINDMILL_WEB_ROOT", "/srv/windmill-web"),
        ];
        let deployment = deployment.map(|(name, value)| (name.into(), value.into()));

        let config = Config::new(&Variables::new(BTreeMap::from(deployment))).unwrap();

        let database = config.database();
        let addresses =
            [config.public_address(), config.internal_address()].map(ListenAddress::as_str);
        let origins: Vec<&str> =
            config.origins().values().iter().map(|origin| origin.to_str().unwrap()).collect();
        assert_eq!(addresses, ["[::1]:9086", "roadmap-internal:8087"]);
        assert_eq!(
            [
                database.engine_connections().get(),
                database.door_connections().get()
            ],
            [16, 4]
        );
        let held = config.held();
        let held = [held.doors(), held.agents(), held.account_agents()].map(ByteCount::get);
        assert_eq!(held, [100_663_296, 33_554_432, 16_777_216]);
        assert_eq!(database.connect().get_database(), Some("windmill_roadmap"));
        assert_eq!(
            database.connect().get_application_name(),
            Some("windmill-roadmap")
        );
        assert_eq!(
            origins,
            [
                "https://windmill.works",
                "https://beta.windmill.works",
                "http://localhost:5173"
            ]
        );
        assert_eq!(
            (config.origins().app().as_str(), config.mcp().api_url()),
            ("https://windmill.works", "https://api.windmill.works")
        );
        assert_eq!(
            config.mcp().origins(),
            &McpOrigins::Listed(vec![HeaderValue::from_static("https://claude.ai")])
        );
        assert_eq!(config.platform().url().as_str(), "http://server:8081/");
        assert_eq!(config.platform().secret().expose(), "Big secret");
        assert_eq!(config.internal_secret().expose(), "Big internal secret");
        assert_eq!(config.telemetry().release(), None);
        assert_eq!(config.web_root(), Path::new("/srv/windmill-web"));
    }

    #[test]
    fn a_variable_the_service_cannot_start_by_is_named_with_what_it_must_hold() {
        let complete = [
            ("ROADMAP_DATABASE_URL", "postgresql://db/windmill_roadmap"),
            ("WINDMILL_APP_URL", "https://windmill.works"),
            ("WINDMILL_API_URL", "https://api.windmill.works"),
            ("ROADMAP_PLATFORM_URL", "http://server:8081"),
            ("ROADMAP_PLATFORM_SECRET", "Big secret"),
            ("ROADMAP_INTERNAL_SECRET", "Big internal secret"),
            ("WINDMILL_WEB_ROOT", "/srv/windmill-web"),
        ];
        let changes: [(&str, Option<OsString>); 13] = [
            ("ROADMAP_DATABASE_URL", None),
            (
                "ROADMAP_DATABASE_URL",
                Some("mysql://db/windmill_roadmap".into()),
            ),
            ("ROADMAP_ENGINE_CONNECTIONS", Some("0".into())),
            ("ROADMAP_DOORS_HELD_MIB", Some("90".into())),
            ("ROADMAP_INTERNAL_ADDRESS", Some("localhost".into())),
            ("ROADMAP_INTERNAL_ADDRESS", Some("big host:8087".into())),
            (
                "ROADMAP_PUBLIC_ADDRESS",
                Some("roadmap-internal:80870".into()),
            ),
            (
                "WINDMILL_ALLOWED_ORIGINS",
                Some("https://Windmill.works".into()),
            ),
            (
                "WINDMILL_ALLOWED_ORIGINS",
                Some("https://windmill.works/app".into()),
            ),
            (
                "ROADMAP_PLATFORM_URL",
                Some("http://server:8081/internal".into()),
            ),
            (
                "ROADMAP_PLATFORM_SECRET",
                Some(OsString::from_vec(b"Big \xff secret".to_vec())),
            ),
            ("ROADMAP_INTERNAL_SECRET", None),
            ("WINDMILL_WEB_ROOT", None),
        ];

        let refusals = changes.map(|(name, value)| {
            let mut deployment =
                BTreeMap::from(complete.map(|(name, value)| (name.into(), value.into())));
            match value {
                Some(value) => deployment.insert(name.into(), value),
                None => deployment.remove(OsStr::new(name)),
            };
            Config::new(&Variables::new(deployment)).err().unwrap().to_string()
        });

        assert_eq!(
            refusals,
            [
                "ROADMAP_DATABASE_URL is not set",
                "ROADMAP_DATABASE_URL is not a PostgreSQL URL, such as postgresql://user:password@host:5432/database",
                "ROADMAP_ENGINE_CONNECTIONS is not a whole number above 0",
                "ROADMAP_DOORS_HELD_MIB is below 91, the MiB whose part for the sync doors holds the 68 their longest answer \
                 takes",
                "ROADMAP_INTERNAL_ADDRESS is not a host and a port, such as 0.0.0.0:8086",
                "ROADMAP_INTERNAL_ADDRESS is not a host and a port, such as 0.0.0.0:8086",
                "ROADMAP_PUBLIC_ADDRESS is not a host and a port, such as 0.0.0.0:8086",
                "WINDMILL_ALLOWED_ORIGINS names something other than an origin as a browser sends it: a scheme, a \
                 lowercase host and a port at most, such as https://windmill.works",
                "WINDMILL_ALLOWED_ORIGINS names something other than an origin as a browser sends it: a scheme, a \
                 lowercase host and a port at most, such as https://windmill.works",
                "ROADMAP_PLATFORM_URL is not the C++ backend's internal listener as http or https, a host and a \
                 port at most, such as http://server:8081",
                "ROADMAP_PLATFORM_SECRET holds bytes that are not UTF-8",
                "ROADMAP_INTERNAL_SECRET is not set",
                "WINDMILL_WEB_ROOT is not set",
            ]
        );
    }
}

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::num::{NonZeroU16, NonZeroUsize};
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
use crate::product::Product;

// The environment as the process was given it: one set empty is unset, one not UTF-8 refused, never altered.
pub struct Variables(BTreeMap<OsString, OsString>);

impl Variables {
    pub fn new(variables: BTreeMap<OsString, OsString>) -> Self {
        Self(variables)
    }

    pub fn optional(&self, name: &str) -> Result<Option<&str>, ConfigError> {
        let Some(value) = self.0.get(OsStr::new(name)) else {
            return Ok(None);
        };

        let value = value.to_str().ok_or_else(|| ConfigError::NotUnicode(name.to_owned()))?;
        Ok(Some(value).filter(|value| !value.is_empty()))
    }

    pub fn required(&self, name: &str) -> Result<&str, ConfigError> {
        self.optional(name)?.ok_or_else(|| ConfigError::Missing(name.to_owned()))
    }

    // A count above 0, or `default` where the variable is unset.
    pub fn count(&self, name: &str, default: NonZeroU16) -> Result<NonZeroU16, ConfigError> {
        let Some(value) = self.optional(name)? else {
            return Ok(default);
        };

        value.parse().map_err(|_| ConfigError::NotACount(name.to_owned()))
    }

    pub fn mebibytes(&self, name: &str, default: NonZeroU16) -> Result<ByteCount, ConfigError> {
        let mebibytes = self.count(name, default)?;
        Ok(ByteCount::new(usize::from(mebibytes.get()) * 1_048_576))
    }

    // Where a service beside this one listens, under which this one names the doors it asks.
    pub fn service_url(&self, name: &str) -> Result<Url, ConfigError> {
        let refused = || ConfigError::NotAServiceUrl(name.to_owned());

        let url = Url::parse(self.required(name)?).map_err(|_| refused())?;
        let is_listener = matches!(url.scheme(), "http" | "https")
            && url.has_host()
            && url.path() == "/"
            && url.query().is_none()
            && url.fragment().is_none()
            && url.username().is_empty()
            && url.password().is_none();
        if !is_listener {
            return Err(refused());
        }

        Ok(url)
    }
}

// Where a listener binds, a host and a port: its host is an IP, or a name on the container's network, resolved as it binds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListenAddress(String);

impl ListenAddress {
    // None where the value is no host and port.
    pub fn new(value: &str) -> Option<Self> {
        let (host, port) = value.rsplit_once(':')?;
        Host::parse(host).ok()?;
        port.parse::<u16>().ok()?;

        Some(Self(value.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

// What requests hold in memory, one setting: the doors' room, and one apart for the agents of a product that serves them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeldRooms {
    doors: ByteCount,
    agents: Option<AgentsRoom>,
}

impl HeldRooms {
    // `variable` says how much is held, and a refusal names it.
    pub fn new(product: Product, variable: &str, held: ByteCount) -> Result<Self, ConfigError> {
        let agents = product.serves_agents().then(|| AgentsRoom::new(held));
        let doors = held.get() - agents.map_or(0, |agents| agents.held().get());
        if doors < Allowance::CLIENT_HELD.get() {
            let longest = Allowance::CLIENT_HELD.get();
            let least = match agents {
                Some(_) => longest * AgentsRoom::PART / (AgentsRoom::PART - 1),
                None => longest,
            };
            return Err(ConfigError::HoldsNoWholeAnswer {
                variable: variable.to_owned(),
                least: ByteCount::new(least),
                longest: Allowance::CLIENT_HELD,
            });
        }

        Ok(Self {
            doors: ByteCount::new(doors),
            agents,
        })
    }

    // The sync doors' bodies and answers, and the apps' own.
    pub fn doors(self) -> ByteCount {
        self.doors
    }

    pub fn agents(self) -> Option<AgentsRoom> {
        self.agents
    }
}

// The agents' part of what requests hold, so that what an agent holds is never room its account's phone needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AgentsRoom {
    held: ByteCount,
}

impl AgentsRoom {
    // A quarter: two of the longest answers fit the doors at 256 MiB, and one beside 28 MiB of pushes at 128.
    pub const PART: usize = 4;

    // Requests of one account's agents at once: each may hold a long answer in memory while it is answered.
    pub const ACCOUNT_REQUESTS: usize = 4;

    pub fn new(held_by_requests: ByteCount) -> Self {
        Self {
            held: ByteCount::new(held_by_requests.get() / Self::PART),
        }
    }

    pub fn held(self) -> ByteCount {
        self.held
    }

    // One account's agents fill half of their room at most, so another account's find the rest.
    pub fn account_held(self) -> ByteCount {
        ByteCount::new(self.held.get() / 2)
    }
}

// What every product's service is deployed with, read once as it starts, each part of it handed its own piece.
pub struct Settings {
    product: Product,
    public_address: ListenAddress,
    internal_address: ListenAddress,
    internal_secret: Secret,
    database: DatabaseConfig,
    held: HeldRooms,
    origins: AllowedOrigins,
    platform: PlatformConfig,
    telemetry: TelemetryConfig,
}

impl Settings {
    pub const DOORS_HELD_MIB: NonZeroU16 = match NonZeroU16::new(256) {
        Some(mebibytes) => mebibytes,
        None => unreachable!(),
    };

    pub fn new(product: Product, variables: &Variables) -> Result<Self, ConfigError> {
        let listen_address = |variable: String, default: String| {
            let value = variables.optional(&variable)?.unwrap_or(&default);
            ListenAddress::new(value).ok_or(ConfigError::NotAListenAddress {
                variable,
                such_as: product.public_address(),
            })
        };
        let public_address =
            listen_address(product.variable("PUBLIC_ADDRESS"), product.public_address())?;
        let internal_address = listen_address(
            product.variable("INTERNAL_ADDRESS"),
            product.internal_address(),
        )?;
        let internal_secret = variables.required(&product.variable("INTERNAL_SECRET"))?;

        let database = DatabaseConfig::new(product, variables)?;
        let doors_held = product.variable("DOORS_HELD_MIB");
        let held = variables.mebibytes(&doors_held, Self::DOORS_HELD_MIB)?;
        let held = HeldRooms::new(product, &doors_held, held)?;

        Ok(Self {
            product,
            public_address,
            internal_address,
            internal_secret: Secret::new(internal_secret),
            database,
            held,
            origins: AllowedOrigins::new(variables)?,
            platform: PlatformConfig::new(product, variables)?,
            telemetry: TelemetryConfig::new(variables)?,
        })
    }

    pub fn product(&self) -> Product {
        self.product
    }

    pub fn public_address(&self) -> &ListenAddress {
        &self.public_address
    }

    pub fn internal_address(&self) -> &ListenAddress {
        &self.internal_address
    }

    // What the platform presents as its bearer to every internal door but `/health`.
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

    pub fn new(product: Product, variables: &Variables) -> Result<Self, ConfigError> {
        let variable = product.variable("DATABASE_URL");
        let url = variables.required(&variable)?;
        if !url.starts_with("postgres://") && !url.starts_with("postgresql://") {
            return Err(ConfigError::NotADatabaseUrl(variable));
        }
        let Ok(connect) = url.parse::<PgConnectOptions>() else {
            return Err(ConfigError::NotADatabaseUrl(variable));
        };

        let engine = variables.count(
            &product.variable("ENGINE_CONNECTIONS"),
            Self::ENGINE_CONNECTIONS,
        )?;
        let doors = variables.count(
            &product.variable("DOOR_CONNECTIONS"),
            Self::DOOR_CONNECTIONS,
        )?;

        Ok(Self {
            connect: connect.application_name(&product.service_name()),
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
    pub fn new(variable: &str, value: &str) -> Result<Self, ConfigError> {
        let refused = || ConfigError::NotAnOrigin(variable.to_owned());

        let named = value.trim_end_matches('/');
        let url = Url::parse(named).map_err(|_| refused())?;
        if url.origin().ascii_serialization() != named {
            return Err(refused());
        }
        let header = HeaderValue::from_str(named).map_err(|_| refused())?;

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

// What a product that serves MCP is deployed with beside: the API that issues its tokens, and its browser origins.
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
    pub fn new(product: Product, variables: &Variables) -> Result<Self, ConfigError> {
        let url = variables.service_url(&product.variable("PLATFORM_URL"))?;
        let secret = variables.required(&product.variable("PLATFORM_SECRET"))?;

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
            dsn: dsn.map_err(|_| ConfigError::NotADsn("SENTRY_DSN".to_owned()))?,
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
    use service_mcp::tools::ToolAnswer;

    #[test]
    fn a_deployment_is_read_by_the_products_own_variables_and_those_every_product_shares() {
        let garden = Product::new("garden", 9000, 9001).with_agents();
        let complete = [
            ("GARDEN_DATABASE_URL", "postgresql://db/windmill_garden"),
            ("GARDEN_ENGINE_CONNECTIONS", "2"),
            ("GARDEN_DOORS_HELD_MIB", "128"),
            ("GARDEN_PLATFORM_URL", "http://server:8081"),
            ("GARDEN_PLATFORM_SECRET", "Big secret"),
            ("GARDEN_INTERNAL_SECRET", "Big internal secret"),
            ("WINDMILL_APP_URL", "https://windmill.works/"),
            ("WINDMILL_ALLOWED_ORIGINS", " ,http://localhost:5173/"),
        ];
        let complete = complete.map(|(name, value)| (name.into(), value.into()));

        let settings = Settings::new(garden, &Variables::new(BTreeMap::from(complete))).unwrap();

        let database = settings.database();
        let held = settings.held();
        assert_eq!(settings.public_address().as_str(), "0.0.0.0:9000");
        assert_eq!(settings.internal_address().as_str(), "0.0.0.0:9001");
        assert_eq!(settings.internal_secret().expose(), "Big internal secret");
        assert_eq!(database.connect().get_database(), Some("windmill_garden"));
        assert_eq!(
            database.connect().get_application_name(),
            Some("windmill-garden")
        );
        assert_eq!(
            [
                database.engine_connections().get(),
                database.door_connections().get()
            ],
            [2, 4]
        );
        let agents = held.agents().unwrap();
        assert_eq!(
            [held.doors(), agents.held(), agents.account_held()].map(ByteCount::get),
            [100_663_296, 33_554_432, 16_777_216]
        );
        assert_eq!(
            settings.origins().values(),
            ["https://windmill.works", "http://localhost:5173"]
        );
        assert_eq!(settings.platform().url().as_str(), "http://server:8081/");
        assert_eq!(settings.platform().secret().expose(), "Big secret");
    }

    #[test]
    fn the_longest_answer_fits_the_agents_room_at_the_least_a_service_may_hold() {
        let garden = Product::new("garden", 9000, 9001).with_agents();
        let mebibytes = |count: usize| ByteCount::new(count * 1024 * 1024);
        let least = HeldRooms::new(garden, "GARDEN_DOORS_HELD_MIB", mebibytes(91)).unwrap();
        let less = HeldRooms::new(garden, "GARDEN_DOORS_HELD_MIB", mebibytes(90));

        // Its request's id comes back beside it, as long as a message may be, each byte three on the wire at most.
        let longest_id = 3 * mebibytes(1).get();
        let agents = least.agents().unwrap();
        assert!(ToolAnswer::MOST_BYTES + longest_id <= agents.held().get());
        assert!(less.is_err(), "a service may hold less than 91 MiB");
    }

    #[test]
    fn a_product_that_serves_no_agents_keeps_all_of_its_room_for_its_doors() {
        let orchard = Product::new("orchard", 9100, 9101);
        let held = |count: usize| {
            let held = ByteCount::new(count * 1024 * 1024);
            HeldRooms::new(orchard, "ORCHARD_DOORS_HELD_MIB", held)
        };

        let least = held(68).unwrap();
        let less = held(67).map_err(|refused| refused.to_string());

        assert_eq!((least.doors().get(), least.agents()), (71_303_168, None));
        assert_eq!(
            less,
            Err(
                "ORCHARD_DOORS_HELD_MIB is below 68, the MiB whose part for the sync doors holds the 68 their longest \
                 answer takes"
                    .to_owned()
            )
        );
    }

    #[test]
    fn a_variable_a_service_cannot_start_by_is_named_with_what_it_must_hold() {
        let garden = Product::new("garden", 9000, 9001).with_agents();
        let complete = [
            ("GARDEN_DATABASE_URL", "postgresql://db/windmill_garden"),
            ("GARDEN_PLATFORM_URL", "http://server:8081"),
            ("GARDEN_PLATFORM_SECRET", "Big secret"),
            ("GARDEN_INTERNAL_SECRET", "Big internal secret"),
            ("WINDMILL_APP_URL", "https://windmill.works"),
        ];
        let changes: [(&str, Option<OsString>); 9] = [
            ("GARDEN_DATABASE_URL", None),
            (
                "GARDEN_DATABASE_URL",
                Some("mysql://db/windmill_garden".into()),
            ),
            ("GARDEN_ENGINE_CONNECTIONS", Some("0".into())),
            ("GARDEN_DOORS_HELD_MIB", Some("90".into())),
            ("GARDEN_INTERNAL_ADDRESS", Some("localhost".into())),
            (
                "GARDEN_PLATFORM_URL",
                Some("http://server:8081/internal".into()),
            ),
            (
                "GARDEN_PLATFORM_SECRET",
                Some(OsString::from_vec(b"Big \xff secret".to_vec())),
            ),
            (
                "WINDMILL_ALLOWED_ORIGINS",
                Some("https://windmill.works/app".into()),
            ),
            ("SENTRY_DSN", Some("Big secret".into())),
        ];

        let refusals = changes.map(|(name, value)| {
            let mut deployment =
                BTreeMap::from(complete.map(|(name, value)| (name.into(), value.into())));
            match value {
                Some(value) => deployment.insert(name.into(), value),
                None => deployment.remove(OsStr::new(name)),
            };
            Settings::new(garden, &Variables::new(deployment)).err().unwrap().to_string()
        });

        assert_eq!(
            refusals,
            [
                "GARDEN_DATABASE_URL is not set",
                "GARDEN_DATABASE_URL is not a PostgreSQL URL, such as postgresql://user:password@host:5432/database",
                "GARDEN_ENGINE_CONNECTIONS is not a whole number above 0",
                "GARDEN_DOORS_HELD_MIB is below 91, the MiB whose part for the sync doors holds the 68 their longest answer \
                 takes",
                "GARDEN_INTERNAL_ADDRESS is not a host and a port, such as 0.0.0.0:9000",
                "GARDEN_PLATFORM_URL is not a service beside this one as http or https, a host and a port at most, such \
                 as http://server:8081",
                "GARDEN_PLATFORM_SECRET holds bytes that are not UTF-8",
                "WINDMILL_ALLOWED_ORIGINS names something other than an origin as a browser sends it: a scheme, a \
                 lowercase host and a port at most, such as https://windmill.works",
                "SENTRY_DSN is not a Sentry DSN",
            ]
        );
    }
}

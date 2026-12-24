use std::sync::Arc;

use axum::Router;
use axum::http::HeaderName;
use service_mcp::endpoint::Endpoint;
use service_mcp::tools::Tools;
use service_process::rate_limit::RateLimit;
use sync_core::limits::ByteCount;
use sync_http::actions::EngineActions;
use sync_http::allowance::Allowance;
use sync_http::doors::Doors;
use sync_http::head::AddressSource;
use sync_http::live::handshake::Origins;
use sync_http::routes::router;
use sync_postgres::claims::ServiceClaim;
use sync_postgres::migrate::{Migrator, migrate};
use sync_postgres::store::{PgProductStorage, PgStore};
use sync_server::admission::gates::{Gates, RandomKeyHash};
use sync_server::engine::{Engine, EngineClock, ServedStore};
use sync_server::live::hub::LiveHub;
use sync_server::ports::clock::Clock;
use sync_server::ports::inverse::Inverses;
use sync_server::ports::product::{Binding, Commands, Elsewhere, Projection, Rules};
use sync_server::ports::store::{ReadTransaction, Store};
use sync_server::runtimes::TokioRuntime;
use sync_server::threads::{CallCeiling, EngineThreads};

use crate::clock::OsEntropy;
use crate::credentials::cache::CredentialCache;
use crate::credentials::platform::PlatformCredentials;
use crate::credentials::platform_client::PlatformClient;
use crate::credentials::revocation::Revocation;
use crate::credentials::session_replicas::{PlatformSessionReplicas, ReplicaReporter};
use crate::engine::accounts::EngineAccounts;
use crate::engine::tool_line::ToolLine;
use crate::engine::turns::AccountTurns;
use crate::errors::StartError;
use crate::internal;
use crate::internal::routes::AccountDoors;
use crate::product::Product;
use crate::public::app_admission::AppAdmission;
use crate::public::body::BodyReader;
use crate::public::cors::{Cors, McpPolicy};
use crate::public::heavy_reads::HeavyReads;
use crate::public::layer::PublicLayer;
use crate::public::mcp::admission::McpAdmission;
use crate::public::mcp::protected_resource::ProtectedResource;
use crate::public::mcp::route::McpRoute;
use crate::running::{Listener, Running, Worker};
use crate::settings::{AgentsRoom, McpConfig, Settings};

// The engine as every service runs it: a product's binding over the service's own database.
pub type HostEngine<R, C, I, E, P> = Engine<PgStore, R, C, I, E, P, TokioRuntime>;

// Every caller of a service, as its platform tells whom a credential names, each answer kept a while.
pub type HostCredentials = CredentialCache<PlatformCredentials>;

// What a product's agents may hold, apart from its apps. A request keeps its exchange until it is answered, so the calls it makes are counted apart from it.
struct AgentAllowances {
    exchanges: Arc<Allowance>,
    calls: Arc<Allowance>,
}

impl AgentAllowances {
    fn new(apps: &Allowance, room: AgentsRoom) -> Self {
        let beside = || {
            Arc::new(apps.beside(
                room.held(),
                room.account_held(),
                AgentsRoom::ACCOUNT_REQUESTS,
            ))
        };

        Self {
            exchanges: beside(),
            calls: beside(),
        }
    }
}

// What a product's routes and workers are composed from, once its store is migrated and claimed and its engine built.
pub struct Host<'s, R, C, I, E, P> {
    settings: &'s Settings,
    clock: Arc<dyn Clock>,
    threads: Arc<EngineThreads>,
    engine: Arc<HostEngine<R, C, I, E, P>>,
    store: PgStore,
    claim: ServiceClaim,
    credentials: Arc<HostCredentials>,
    hub: Arc<LiveHub>,
    addresses: AddressSource,
    sync: Router,
    apps: Arc<Allowance>,
    agents: Option<AgentAllowances>,
    mcp: Router,
    mcp_policy: Option<McpPolicy>,
    workers: Vec<Box<dyn Worker>>,
}

impl<R, C, I, E, P> Host<'_, R, C, I, E, P> {
    // Where the edge writes the client's address over whatever the client sent.
    pub const CLIENT_ADDRESS: &str = "cf-connecting-ip";
}

impl<'s, R, C, I, E, P> Host<'s, R, C, I, E, P>
where
    R: Rules<PgProductStorage> + 'static,
    C: Commands<PgProductStorage> + 'static,
    I: Inverses<PgProductStorage> + 'static,
    E: Elsewhere<PgProductStorage> + 'static,
    P: Projection<PgProductStorage> + 'static,
{
    // `clock` is the wall time every part reads; `schema` is the product's own, migrated after the engine's.
    pub async fn start(
        settings: &'s Settings,
        clock: Arc<dyn Clock>,
        binding: Binding<R, C, I, E, P>,
        schema: &Migrator,
    ) -> Result<Self, StartError> {
        let product = settings.product();
        let database = settings.database();
        let registry = Arc::clone(binding.registry());

        let platform = PlatformClient::new(settings.platform()).map_err(StartError::Platform)?;
        let platform = Arc::new(platform);
        let credentials = PlatformCredentials::new(product, Arc::clone(&platform));
        let credentials = Arc::new(CredentialCache::new(credentials, Arc::clone(&clock)));
        let platform_replicas = PlatformSessionReplicas::new(product, platform);

        let workers = database.engine_connections().workers();
        let threads = Arc::new(EngineThreads::new(workers).map_err(StartError::EngineThreads)?);

        let store = PgStore::new(
            database.connect().clone(),
            database.door_pool(),
            Arc::clone(&registry),
        );

        migrate(store.pool()).await?;
        schema
            .run(store.pool())
            .await
            .map_err(|error| StartError::MigrateProduct { product, error })?;

        let created = store.create().await.map_err(StartError::Create)?;
        if created {
            tracing::info!("the store is created under a fresh epoch");
        }

        let claim = ServiceClaim::new(&store).await?;

        let mut read = store.read().await.map_err(StartError::ReadOpen)?;
        let epoch = read.find_epoch().await.map_err(StartError::ReadEpoch)?;
        let floor = read.find_clock_floor().await.map_err(StartError::ReadClockFloor)?;
        drop(read);
        let floor_clock = floor.clock().map_err(StartError::ClockFloor)?;

        let hub = Arc::new(LiveHub::new(Arc::clone(&clock)));
        let engine_connect = database.connect().clone();
        let engine_pool = database.engine_pool();
        let engine_hub = Arc::clone(&hub);
        let engine_epoch = epoch.clone();
        let engine_wall = Arc::clone(&clock);
        let engine = threads
            .run(async move {
                let store = PgStore::new(engine_connect, engine_pool, registry);
                Engine::new(
                    ServedStore::new(store, engine_epoch),
                    binding,
                    EngineClock::new(floor_clock, engine_wall),
                    Gates::new(Arc::new(RandomKeyHash::new())),
                    Arc::new(OsEntropy),
                    engine_hub,
                    TokioRuntime::new(),
                )
            })
            .await
            .map_err(StartError::EngineRefused)?;
        let engine = Arc::new(engine.map_err(StartError::Engine)?);

        let (replica_reports, _reporting) = ReplicaReporter::new(platform_replicas).start();
        // `with_registry` copies the door store, which is not Clone: the doors' reads share its pool.
        let door_reads = store.with_registry(Arc::clone(store.registry()));
        let actions = EngineActions::new(
            door_reads,
            Arc::clone(&engine),
            Arc::clone(&credentials),
            replica_reports,
            Arc::clone(&hub),
        );
        let actions = actions.map_err(StartError::Doors)?;

        let held = settings.held();
        let addresses = AddressSource::Edge(HeaderName::from_static(Self::CLIENT_ADDRESS));
        let doors = Doors::new(
            actions,
            Arc::clone(&threads),
            held.doors(),
            addresses.clone(),
            Origins::new(settings.origins().values()),
            epoch,
        );
        // The apps' calls and bodies count with their pushes and pulls; agents have a room apart and the same turns.
        let apps = Arc::clone(doors.allowance());
        let agents = held.agents().map(|room| AgentAllowances::new(&apps, room));

        Ok(Self {
            settings,
            clock,
            threads,
            engine,
            store,
            claim,
            credentials,
            hub,
            addresses,
            sync: Router::new().nest(&product.base_path(), router(doors)),
            apps,
            agents,
            mcp: Router::new(),
            mcp_policy: None,
            workers: Vec::new(),
        })
    }

    pub fn product(&self) -> Product {
        self.settings.product()
    }

    pub fn clock(&self) -> &Arc<dyn Clock> {
        &self.clock
    }

    pub fn engine(&self) -> &Arc<HostEngine<R, C, I, E, P>> {
        &self.engine
    }

    // The service's own reads and writes beside the engine's, over the doors' connections.
    pub fn store(&self) -> Arc<PgStore> {
        Arc::new(self.store.with_registry(Arc::clone(self.store.registry())))
    }

    // An app's calls into the engine, counted with its pushes and pulls.
    pub fn app_turns(&self) -> AccountTurns {
        AccountTurns::new(Arc::clone(&self.threads), Arc::clone(&self.apps))
    }

    // An agent's calls into the engine, counted apart from the request that makes them.
    pub fn agent_turns(&self) -> Result<AccountTurns, StartError> {
        let agents = self.agents.as_ref().ok_or(StartError::NoAgents(self.product()))?;

        Ok(AccountTurns::new(
            Arc::clone(&self.threads),
            Arc::clone(&agents.calls),
        ))
    }

    // A quarter of the engine's threads for one kind of long call; the kinds that share one share its places.
    pub fn ceiling(&self) -> Arc<CallCeiling> {
        Arc::new(CallCeiling::new(self.threads.workers()))
    }

    pub fn app_admission(&self) -> AppAdmission<HostCredentials> {
        AppAdmission::new(Arc::clone(&self.credentials))
    }

    // A REST route's bodies, each `most` bytes long at the longest, in the room the apps' pushes share.
    pub fn app_bodies(&self, most: ByteCount) -> BodyReader {
        BodyReader::new(
            Arc::clone(&self.apps),
            Arc::clone(&self.threads),
            self.addresses.clone(),
            most,
        )
    }

    // Where a request's own address is read, for a route that asks for nobody.
    pub fn addresses(&self) -> &AddressSource {
        &self.addresses
    }

    // A line of its own for a product's heavy reads, and a room apart from the sync doors': `held` in all, and one client's part of it and requests.
    pub fn heavy_reads(
        &self,
        at_once: usize,
        held: ByteCount,
        client_held: ByteCount,
        client_requests: usize,
    ) -> HeavyReads {
        let room = self.apps.beside(held, client_held, client_requests);
        HeavyReads::new(Arc::new(room), at_once)
    }

    // The product's tools at its MCP path in one line, with the document that says who issues its tokens and its origin policy.
    pub fn with_mcp<T: Tools<Tool: PartialEq> + 'static>(
        self,
        config: &McpConfig,
        tools: T,
        at_once: usize,
    ) -> Result<Self, StartError> {
        let product = self.product();
        let agents = self.agents.as_ref().ok_or(StartError::NoAgents(product))?;

        let tools = ToolLine::new(tools, at_once)?;
        let endpoint = Endpoint::new(product.operation("mcp"), tools)?;
        let grants = endpoint.catalogue().grants();
        let protected_resource = ProtectedResource::new(product, config.api_url(), grants);
        let admission = McpAdmission::new(
            product,
            Arc::clone(&self.credentials),
            &protected_resource.metadata_url(),
        );
        let bodies = BodyReader::new(
            Arc::clone(&agents.exchanges),
            Arc::clone(&self.threads),
            self.addresses.clone(),
            McpRoute::<ToolLine<T>, HostCredentials>::BODY_BYTES,
        );
        let origins = config.origins().clone();
        let route = McpRoute::new(product, endpoint, admission, origins.clone(), bodies);

        Ok(Self {
            mcp: route.router().merge(protected_resource.router()),
            mcp_policy: Some(McpPolicy::new(product.mcp_path(), origins)),
            ..self
        })
    }

    pub fn with_worker(mut self, worker: impl Worker) -> Self {
        self.workers.push(Box::new(worker));
        self
    }

    // Both listeners bound: `public` served beside the sync doors, `internal` behind the internal secret.
    pub async fn listen(self, public: Router, internal: Router) -> Result<Running, StartError> {
        let product = self.product();

        // The internal doors act on the engine as the sync doors do; a revocation clears what every door shares.
        let accounts = EngineAccounts::new(
            Arc::clone(&self.threads),
            Arc::clone(&self.engine),
            self.ceiling(),
        );
        let revocation = Revocation::new(Arc::clone(&self.credentials), Arc::clone(&self.hub));
        let internal_routes = internal::routes::router(
            self.store.pool().clone(),
            self.settings.internal_secret().clone(),
            AccountDoors::new(product, accounts, revocation),
            internal,
        );

        let cors = Cors::new(self.settings.origins().clone(), self.mcp_policy);
        let layer = PublicLayer::new(product, cors, RateLimit::new(), self.addresses);
        let public_routes = layer.wrap(self.sync.merge(self.mcp).merge(public));

        let public = Listener::Public.bind(self.settings.public_address()).await?;
        let internal = Listener::Internal.bind(self.settings.internal_address()).await?;

        Ok(Running::new(
            self.threads,
            self.store,
            self.claim,
            self.workers,
            (public, public_routes),
            (internal, internal_routes),
        ))
    }
}

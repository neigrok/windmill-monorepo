use std::net::SocketAddr;
use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::time::Duration;

use actions::calls::CallCeiling;
use actions::create_subtree::CreateSubtree;
use actions::create_tree::CreateTree;
use actions::describe_fork::DescribeFork;
use actions::edit_account::EditAccount;
use actions::edit_tree::EditTree;
use actions::edits::StoreEdits;
use actions::fork_tree::ForkTree;
use actions::read_activity::ReadActivity;
use actions::read_gallery::ReadGallery;
use actions::read_progress::ReadProgress;
use actions::read_shared_roadmap::ReadSharedRoadmap;
use actions::reads::StoreReads;
use axum::Router;
use axum::http::HeaderName;
use binding::binding::{RoadmapBinding, RoadmapProjection};
use domain::addresses::AppOrigin;
use futures_util::FutureExt;
use mcp::protocol::Endpoint;
use storage::activity::PgActivity;
use storage::batch::PgBatchWriter;
use storage::forks::PgForks;
use storage::listings::PgListings;
use storage::schema::MIGRATOR;
use sync_http::actions::EngineActions;
use sync_http::connections::Connections;
use sync_http::doors::Doors;
use sync_http::head::AddressSource;
use sync_http::live::handshake::Origins;
use sync_http::routes::router;
use sync_postgres::claims::ServiceClaim;
use sync_postgres::migrate::migrate;
use sync_postgres::store::PgStore;
use sync_server::admission::gates::{Gates, RandomKeyHash};
use sync_server::engine::{Engine, EngineClock, ServedStore};
use sync_server::live::hub::LiveHub;
use sync_server::ports::clock::Clock;
use sync_server::ports::store::{ReadTransaction, Store};
use sync_server::runtimes::TokioRuntime;
use sync_server::threads::EngineThreads;
use tokio::net::TcpListener;
use tokio::signal::unix::{SignalKind, signal};
use tokio::task::JoinSet;
use tokio::time::MissedTickBehavior;
use tokio_util::sync::CancellationToken;

use crate::clock::OsEntropy;
use crate::config::{Config, HeldRooms};
use crate::credentials::admission::{AppAdmission, McpAdmission};
use crate::credentials::cache::CredentialCache;
use crate::credentials::platform::PlatformCredentials;
use crate::credentials::revocation::Revocation;
use crate::credentials::session_replicas::{PlatformSessionReplicas, ReplicaReporter};
use crate::engine_calls::EngineCalls;
use crate::errors::{RunError, ServiceError, StartError};
use crate::internal;
use crate::internal::accounts::EngineAccounts;
use crate::internal::routes::InternalDoors;
use crate::internal::signup_forks::ActionForks;
use crate::listing_worker::{ListingWorker, PgListingPass};
use crate::public::body::BodyReader;
use crate::public::cors::Cors;
use crate::public::layer::PublicLayer;
use crate::public::pages;
use crate::public::pages::routes::PageRoutes;
use crate::public::pages::shell::WebRoot;
use crate::public::rate_limit::RateLimit;
use crate::public::routes;
use crate::public::routes::fork_tree::ForkTreeIn;
use crate::public::routes::mcp::McpRoute;
use crate::public::routes::protected_resource::ProtectedResource;
use crate::public::routes::{AppRoutes, ServedMcp};

// One of the service's two listeners.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Listener {
    Public,
    Internal,
}

impl Listener {
    pub fn name(self) -> &'static str {
        match self {
            Self::Public => "public",
            Self::Internal => "internal",
        }
    }

    // Serves until `serving` ends, then answers why, named: it stopped by itself, or it panicked.
    pub async fn serve(self, serving: impl Future<Output = ()>) -> RunError {
        let served = AssertUnwindSafe(serving).catch_unwind().await;

        match served {
            Ok(()) => RunError::ListenerEnded(self),
            Err(_) => RunError::ListenerPanicked(self),
        }
    }
}

// The composition root: what the service holds from its start until it stops.
pub struct Service {
    engine: Arc<EngineThreads>,
    door_store: PgStore,
    internal_routes: Router,
    claim: ServiceClaim,
    listings: ListingWorker<PgListingPass>,
    sync: Router,
    public: TcpListener,
    internal: TcpListener,
    layer: PublicLayer,
}

impl Service {
    // Where the sync doors are mounted: `/roadmap/v1/sync/hello`, `push`, `pull` and `live`.
    pub const SYNC_BASE: &str = "/roadmap";

    // Where the edge writes the client's address over whatever the client sent.
    pub const CLIENT_ADDRESS: &str = "cf-connecting-ip";

    // How often the store's claim is asked whether it stands: a service that lost it stops.
    pub const CLAIM_CONFIRM: Duration = Duration::from_secs(5);

    // How long the listing worker rests while no listing is stale, and after a pass that failed or panicked.
    pub const LISTING_REST: Duration = Duration::from_secs(2);

    // Starts and serves until SIGTERM, SIGINT or `stop`, which stop the start too; logs once the failure it ends by.
    pub async fn run(
        config: &Config,
        clock: Arc<dyn Clock>,
        stop: CancellationToken,
    ) -> Result<(), ServiceError> {
        let mut terminate = signal(SignalKind::terminate()).map_err(ServiceError::Signals)?;
        let mut interrupt = signal(SignalKind::interrupt()).map_err(ServiceError::Signals)?;
        let signalled = stop.clone();
        tokio::spawn(async move {
            tokio::select! {
                _ = terminate.recv() => {}
                _ = interrupt.recv() => {}
                () = signalled.cancelled() => return,
            }
            tracing::info!("the service is asked to stop");
            signalled.cancel();
        });

        let started = tokio::select! {
            started = Self::start(config, clock) => started,
            () = stop.cancelled() => {
                tracing::info!("the service stops before it serves");
                return Ok(());
            }
        };
        let service = match started {
            Ok(service) => service,
            Err(error) => {
                tracing::error!(%error, "the service did not start");
                return Err(ServiceError::Start(error));
            }
        };

        service.serve(stop).await?;
        Ok(())
    }

    // `clock` is the wall time every part reads: the engine, the credentials' cache, the live hub and the listings.
    pub async fn start(config: &Config, clock: Arc<dyn Clock>) -> Result<Self, StartError> {
        let web_root = WebRoot::new(config.web_root()).await?;

        let database = config.database();
        let binding = RoadmapBinding::new().map_err(StartError::Binding)?;
        let codec = Arc::clone(binding.codec());
        let projection = RoadmapProjection::new(
            Arc::clone(&codec),
            PgActivity::new(),
            PgForks::new(),
            PgBatchWriter::tables(),
        );
        let binding = binding.into_binding(projection).map_err(StartError::Binding)?;
        let registry = Arc::clone(binding.registry());

        let platform = PlatformCredentials::new(config.platform()).map_err(StartError::Platform)?;
        let credentials = Arc::new(CredentialCache::new(platform, Arc::clone(&clock)));
        let platform_replicas = PlatformSessionReplicas::new(config.platform())?;

        let workers = database.engine_connections().workers();
        let engine = Arc::new(EngineThreads::new(workers).map_err(StartError::EngineThreads)?);

        let door_store = PgStore::new(
            database.connect().clone(),
            database.door_pool(),
            Arc::clone(&registry),
        );

        migrate(door_store.pool()).await?;
        MIGRATOR.run(door_store.pool()).await.map_err(StartError::MigrateRoadmap)?;

        let created = door_store.create().await.map_err(StartError::Create)?;
        if created {
            tracing::info!("the store is created under a fresh epoch");
        }

        let claim = ServiceClaim::new(&door_store).await?;
        let pass = PgListingPass::new(
            door_store.with_registry(Arc::clone(door_store.registry())),
            Arc::clone(&codec),
            Arc::clone(&clock),
        );
        let listings = ListingWorker::new(pass, Self::LISTING_REST);

        let mut read = door_store.read().await.map_err(StartError::ReadOpen)?;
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
        let composed = engine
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
        let composed = Arc::new(composed.map_err(StartError::Engine)?);

        let (replica_reports, _reporting) = ReplicaReporter::new(platform_replicas).start();
        // `with_registry` copies the door store, which is not Clone: the doors' reads share its pool.
        let door_reads = door_store.with_registry(Arc::clone(door_store.registry()));
        let actions = EngineActions::new(
            door_reads,
            Arc::clone(&composed),
            Arc::clone(&credentials),
            replica_reports,
            Arc::clone(&hub),
        );
        let actions = actions.map_err(StartError::Doors)?;

        let addresses = AddressSource::Edge(HeaderName::from_static(Self::CLIENT_ADDRESS));
        let origins = Origins::new(config.origins().values());
        let doors = Doors::new(
            actions,
            Arc::clone(&engine),
            config.held().doors(),
            addresses.clone(),
            origins,
            epoch,
        );
        // The apps' calls and bodies count with their pushes and pulls; agents have a room apart and the same turns.
        let allowance = Arc::clone(doors.allowance());
        let held = config.held();
        let agents_room = Arc::new(allowance.beside(
            held.agents(),
            held.account_agents(),
            HeldRooms::ACCOUNT_AGENTS,
        ));
        // A request keeps its exchange until it is answered, so the calls it makes are counted apart from it.
        let agents_calls = Arc::new(allowance.beside(
            held.agents(),
            held.account_agents(),
            HeldRooms::ACCOUNT_AGENTS,
        ));

        // Forks (both doors together) and erasures each run under a ceiling, so no long call holds every thread.
        let fork_ceiling = Arc::new(CallCeiling::new(workers.get()));
        let erasure_ceiling = Arc::new(CallCeiling::new(workers.get()));

        // The internal doors act on the engine as the sync doors do; a revocation clears what every door shares.
        let accounts =
            EngineAccounts::new(Arc::clone(&engine), Arc::clone(&composed), erasure_ceiling);
        let revocation = Revocation::new(Arc::clone(&credentials), Arc::clone(&hub));
        let fork_reads = Arc::new(door_store.with_registry(Arc::clone(door_store.registry())));
        let calls = EngineCalls::new(
            Arc::clone(&engine),
            Arc::clone(&composed),
            Arc::clone(&codec),
            Arc::clone(&allowance),
        );
        let forks = ActionForks::new(
            DescribeFork::new(Arc::clone(&fork_reads), Arc::clone(&codec)),
            ForkTree::new(
                fork_reads,
                calls,
                Arc::clone(&codec),
                Arc::clone(&fork_ceiling),
            ),
        );
        let internal_doors = InternalDoors::new(accounts, forks, revocation);
        let internal_secret = config.internal_secret().clone();
        let internal_routes =
            internal::routes::router(door_store.pool().clone(), internal_secret, internal_doors);

        // The apps' REST routes read the store as the doors do and fork through the engine as the sign-up plant does.
        let app_store = Arc::new(door_store.with_registry(Arc::clone(door_store.registry())));
        let app_calls = EngineCalls::new(
            Arc::clone(&engine),
            Arc::clone(&composed),
            Arc::clone(&codec),
            Arc::clone(&allowance),
        );
        let fork_bodies = BodyReader::new(
            allowance,
            Arc::clone(&engine),
            addresses.clone(),
            ForkTreeIn::BODY_BYTES,
        );
        let app = AppRoutes::new(
            AppAdmission::new(Arc::clone(&credentials)),
            fork_bodies,
            ForkTree::new(
                Arc::clone(&app_store),
                app_calls,
                Arc::clone(&codec),
                fork_ceiling,
            ),
            ReadProgress::new(Arc::clone(&app_store), Arc::clone(&codec)),
            ReadActivity::new(
                Arc::clone(&app_store),
                Arc::clone(&codec),
                PgActivity::new(),
            ),
            ReadGallery::new(
                Arc::clone(&app_store),
                Arc::clone(&codec),
                PgListings::new(),
                PgForks::new(),
            ),
        );

        // The pages read the store as the apps' REST routes do, as anyone with a link reads it.
        let shared_roadmap =
            ReadSharedRoadmap::new(Arc::clone(&app_store), Arc::clone(&codec), PgForks::new());
        let page_gallery = ReadGallery::new(
            app_store,
            Arc::clone(&codec),
            PgListings::new(),
            PgForks::new(),
        );
        let app_origin = AppOrigin::new(config.origins().app().as_str());
        let pages = PageRoutes::new(web_root, app_origin.clone(), shared_roadmap, page_gallery);

        let mcp_config = config.mcp();
        let mcp_store = Arc::new(door_store.with_registry(Arc::clone(door_store.registry())));
        let reads = StoreReads::new(Arc::clone(&mcp_store), Arc::clone(&codec));
        let edit_calls = || {
            EngineCalls::new(
                Arc::clone(&engine),
                Arc::clone(&composed),
                Arc::clone(&codec),
                Arc::clone(&agents_calls),
            )
        };
        // Foundings and plantings run under their own ceiling, as forks do; ids sent with no requestId are the host's.
        let planting_ceiling = Arc::new(CallCeiling::new(workers.get()));
        let edits = StoreEdits::new(
            EditTree::new(Arc::clone(&mcp_store), edit_calls(), Arc::clone(&codec)),
            EditAccount::new(
                Arc::clone(&mcp_store),
                edit_calls(),
                Arc::clone(&codec),
                Arc::new(OsEntropy),
            ),
            CreateTree::new(
                Arc::clone(&mcp_store),
                edit_calls(),
                Arc::clone(&codec),
                Arc::new(OsEntropy),
                Arc::clone(&planting_ceiling),
            ),
            CreateSubtree::new(
                mcp_store,
                edit_calls(),
                codec,
                Arc::new(OsEntropy),
                planting_ceiling,
            ),
        );
        let endpoint = Endpoint::new(reads, edits, app_origin);
        let protected_resource = ProtectedResource::new(mcp_config.api_url());
        let admission =
            McpAdmission::new(Arc::clone(&credentials), &protected_resource.metadata_url());
        let mcp_bodies = BodyReader::new(
            agents_room,
            Arc::clone(&engine),
            addresses.clone(),
            ServedMcp::BODY_BYTES,
        );
        let mcp = McpRoute::new(
            endpoint,
            admission,
            mcp_config.origins().clone(),
            mcp_bodies,
        );
        let sync = Router::new()
            .nest(Self::SYNC_BASE, router(doors))
            .merge(routes::router(
                Arc::new(mcp),
                Arc::new(protected_resource),
                Arc::new(app),
            ))
            .merge(pages::routes::router(Arc::new(pages)));

        let public_address = config.public_address();
        let public =
            TcpListener::bind(public_address.as_str()).await.map_err(|error| StartError::Bind {
                listener: Listener::Public,
                address: public_address.clone(),
                error,
            })?;

        let internal_address = config.internal_address();
        let internal = TcpListener::bind(internal_address.as_str()).await.map_err(|error| {
            StartError::Bind {
                listener: Listener::Internal,
                address: internal_address.clone(),
                error,
            }
        })?;

        let cors = Cors::new(config.origins().clone(), config.mcp().origins().clone());
        let layer = PublicLayer::new(cors, RateLimit::new(), addresses);

        Ok(Self {
            engine,
            door_store,
            internal_routes,
            claim,
            listings,
            sync,
            public,
            internal,
            layer,
        })
    }

    pub fn public_address(&self) -> Result<SocketAddr, std::io::Error> {
        self.public.local_addr()
    }

    pub fn internal_address(&self) -> Result<SocketAddr, std::io::Error> {
        self.internal.local_addr()
    }

    // Serves until `stop`, a lost claim or an ended listener, then stops both listeners and gives the claim up.
    pub async fn serve(self, stop: CancellationToken) -> Result<(), RunError> {
        let Self {
            engine,
            door_store,
            internal_routes,
            mut claim,
            listings,
            sync,
            public,
            internal,
            layer,
        } = self;

        let listeners_stop = CancellationToken::new();
        let mut listeners = JoinSet::new();

        let public_routes = layer.wrap(sync);
        let public_stop = listeners_stop.clone();
        let public_serving = Connections::new(engine).serve(public, public_routes, public_stop);
        listeners.spawn(Listener::Public.serve(public_serving));

        let internal_stop = listeners_stop.clone().cancelled_owned();
        let internal_serving = async move {
            let served =
                axum::serve(internal, internal_routes).with_graceful_shutdown(internal_stop).await;
            match served {
                Ok(()) => {}
                Err(error) => unreachable!("axum's serve never fails: {error}"),
            }
        };
        listeners.spawn(Listener::Internal.serve(internal_serving));

        let worker_stop = listeners_stop.clone();
        let worker = tokio::spawn(listings.run(worker_stop));
        tracing::info!("the service serves");

        let mut confirm = tokio::time::interval(Self::CLAIM_CONFIRM);
        confirm.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let ended = loop {
            tokio::select! {
                () = stop.cancelled() => break Ok(()),
                _ = confirm.tick() => {
                    if let Err(fault) = claim.confirm().await {
                        break Err(RunError::ClaimLost(fault));
                    }
                }
                listener = listeners.join_next() => match listener {
                    Some(Ok(ended)) => break Err(ended),
                    Some(Err(error)) => unreachable!("a listener's task catches its panic: {error}"),
                    None => unreachable!("both listeners were spawned"),
                },
            }
        };
        if let Err(error) = &ended {
            tracing::error!(%error, "the service stops");
        }

        listeners_stop.cancel();
        while listeners.join_next().await.is_some() {}
        if let Err(error) = worker.await {
            tracing::error!(%error, "the listing worker panicked");
        }

        if let Err(fault) = claim.release().await {
            tracing::warn!(%fault, "the store's claim was not given up: it ends with its session");
        }
        door_store.pool().close().await;
        tracing::info!("the service stopped");
        ended
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_listener_that_stops_by_itself_or_panics_is_named() {
        let ended = [
            Listener::Public.serve(async {}).await,
            Listener::Internal.serve(async { panic!("Big panic") }).await,
        ];

        let ended = ended.map(|error| error.to_string());
        assert_eq!(
            ended,
            [
                "the public listener stopped by itself",
                "the internal listener panicked"
            ]
        );
    }
}

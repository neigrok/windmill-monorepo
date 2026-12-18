use std::net::SocketAddr;
use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::http::HeaderName;
use futures_util::FutureExt;
use sync_core::declarations::registry::Registry;
use sync_core::json::Json;
use sync_http::connections::Connections;
use sync_http::head::AddressSource;
use sync_postgres::claims::ServiceClaim;
use sync_postgres::errors::store_fault;
use sync_postgres::meta::PgMeta;
use sync_postgres::migrate::migrate;
use sync_postgres::store::PgStore;
use sync_server::threads::EngineThreads;
use tokio::net::TcpListener;
use tokio::signal::unix::{SignalKind, signal};
use tokio::task::JoinSet;
use tokio::time::MissedTickBehavior;
use tokio_util::sync::CancellationToken;

use crate::clock::WallClock;
use crate::config::Config;
use crate::credentials::cache::CredentialCache;
use crate::credentials::platform::PlatformCredentials;
use crate::errors::{RunError, ServiceError, StartError};
use crate::internal;
use crate::public::cors::Cors;
use crate::public::layer::PublicLayer;
use crate::public::rate_limit::RateLimit;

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
    engine_store: PgStore,
    door_store: PgStore,
    claim: ServiceClaim,
    credentials: CredentialCache<PlatformCredentials>,
    public: TcpListener,
    internal: TcpListener,
    layer: PublicLayer,
}

impl Service {
    // Until the rails registry is bound (roadmap-service.md §6.1): it declares no type, so the claim records no rule.
    pub const UNBOUND_REGISTRY: &str = r#"{"registry":"roadmap","version":1,"minVersion":1,"products":{},"types":[],"commands":[]}"#;

    // Where the edge writes the client's address over whatever the client sent (roadmap-service.md §8.1).
    pub const CLIENT_ADDRESS: &str = "cf-connecting-ip";

    // How often the store's claim is asked whether it stands (sync-server.md §9.2): a service that lost it stops.
    pub const CLAIM_CONFIRM: Duration = Duration::from_secs(5);

    // Starts and serves until SIGTERM, SIGINT or `stop`, which stop the start too; logs once the failure it ends by.
    pub async fn run(config: &Config, stop: CancellationToken) -> Result<(), ServiceError> {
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
            started = Self::start(config) => started,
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

    pub async fn start(config: &Config) -> Result<Self, StartError> {
        let database = config.database();
        let registry = match Json::parse(Self::UNBOUND_REGISTRY.as_bytes())
            .map(|json| Registry::load(&json))
        {
            Ok(Ok(registry)) => Arc::new(registry),
            Ok(Err(error)) => unreachable!("the unbound registry loads: {error}"),
            Err(error) => unreachable!("the unbound registry is JSON: {error}"),
        };

        let platform = PlatformCredentials::new(config.platform()).map_err(StartError::Platform)?;
        let credentials = CredentialCache::new(platform, Arc::new(WallClock));

        let workers = database.engine_connections().workers();
        let engine = Arc::new(EngineThreads::new(workers).map_err(StartError::EngineThreads)?);

        let engine_connect = database.connect().clone();
        let engine_pool = database.engine_pool();
        let engine_registry = Arc::clone(&registry);
        let engine_store = engine
            .run(async move { PgStore::new(engine_connect, engine_pool, engine_registry) })
            .await
            .map_err(StartError::EngineRefused)?;

        let door_store = PgStore::new(database.connect().clone(), database.door_pool(), registry);

        migrate(door_store.pool()).await?;

        let connection = door_store.pool().acquire().await;
        let mut connection = connection.map_err(|error| StartError::Create(store_fault(error)))?;
        let created = PgMeta::new(&mut connection).create().await.map_err(StartError::Create)?;
        drop(connection);
        if created {
            tracing::info!("the store is created under a fresh epoch");
        }

        let claim = ServiceClaim::new(&door_store).await?;

        let public =
            TcpListener::bind(config.public_address()).await.map_err(|error| StartError::Bind {
                listener: Listener::Public,
                address: config.public_address(),
                error,
            })?;
        let internal = TcpListener::bind(config.internal_address()).await.map_err(|error| {
            StartError::Bind {
                listener: Listener::Internal,
                address: config.internal_address(),
                error,
            }
        })?;

        let addresses = AddressSource::Edge(HeaderName::from_static(Self::CLIENT_ADDRESS));
        let cors = Cors::new(config.origins().clone());
        let layer = PublicLayer::new(cors, RateLimit::new(), addresses);

        Ok(Self {
            engine,
            engine_store,
            door_store,
            claim,
            credentials,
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
            engine_store,
            door_store,
            mut claim,
            credentials,
            public,
            internal,
            layer,
        } = self;

        let listeners_stop = CancellationToken::new();
        let mut listeners = JoinSet::new();

        let public_routes = layer.wrap(Router::new());
        let public_stop = listeners_stop.clone();
        let public_serving = Connections::new(engine).serve(public, public_routes, public_stop);
        listeners.spawn(Listener::Public.serve(public_serving));

        let internal_routes = internal::routes::router(door_store.pool().clone());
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
        drop(engine_store);
        drop(credentials);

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

    #[test]
    fn the_unbound_registry_declares_nothing() {
        let json = Json::parse(Service::UNBOUND_REGISTRY.as_bytes()).unwrap();

        let registry = Registry::load(&json).unwrap();

        assert_eq!(registry.types().len(), 0);
        assert_eq!(registry.commands().len(), 0);
    }
}

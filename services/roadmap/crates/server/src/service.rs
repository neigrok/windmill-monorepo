use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::http::HeaderName;
use sync_core::declarations::registry::Registry;
use sync_core::json::Json;
use sync_http::connections::Connections;
use sync_http::head::AddressSource;
use sync_postgres::claims::ServiceClaim;
use sync_postgres::meta::PgMeta;
use sync_postgres::migrate::migrate;
use sync_postgres::store::PgStore;
use sync_server::ports::store::Epoch;
use sync_server::threads::EngineThreads;
use tokio::net::TcpListener;
use tokio::task::JoinSet;
use tokio::time::MissedTickBehavior;
use tokio_util::sync::CancellationToken;

use crate::config::Config;
use crate::errors::{Listener, RunError, StartError};
use crate::internal;
use crate::public::cors::Cors;
use crate::public::layer::PublicLayer;
use crate::public::rate_limit::RateLimit;

// The composition root: what the service holds from its start until it stops.
pub struct Service {
    engine: Arc<EngineThreads>,
    engine_store: PgStore,
    door_store: PgStore,
    claim: ServiceClaim,
    public: TcpListener,
    internal: TcpListener,
    layer: PublicLayer,
}

impl Service {
    // Until the rails registry is bound (roadmap-service.md §6.1): it declares no type, so the claim records no rule.
    pub const UNBOUND_REGISTRY: &str = r#"{"registry":"roadmap","version":1,"minVersion":1,"products":{},"types":[],"commands":[]}"#;

    // Where the edge writes the client's address over whatever the client sent (roadmap-service.md §8.1).
    pub const CLIENT_ADDRESS: &str = "cf-connecting-ip";

    // How often the store's claim is asked whether it still stands: a service that lost it stops.
    pub const CLAIM_CONFIRM: Duration = Duration::from_secs(5);

    pub async fn start(config: &Config) -> Result<Self, StartError> {
        let database = config.database();
        let registry = match Json::parse(Self::UNBOUND_REGISTRY.as_bytes())
            .map(|json| Registry::load(&json))
        {
            Ok(Ok(registry)) => Arc::new(registry),
            Ok(Err(error)) => unreachable!("the unbound registry loads: {error}"),
            Err(error) => unreachable!("the unbound registry is JSON: {error}"),
        };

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

        let mut drawn = [0_u8; 16];
        getrandom::fill(&mut drawn).map_err(StartError::Entropy)?;
        let epoch: String = drawn.iter().map(|byte| format!("{byte:02x}")).collect();
        let mut connection = door_store.pool().acquire().await.map_err(StartError::Connect)?;
        let created = PgMeta::new(&mut connection).insert(&Epoch::new(&epoch)).await;
        if created.map_err(StartError::Create)? {
            tracing::info!("the store is created under a fresh epoch");
        }
        drop(connection);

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
            public,
            internal,
            layer,
        } = self;

        let listeners_stop = CancellationToken::new();
        let mut listeners = JoinSet::new();
        let public_routes = layer.wrap(Router::new());
        let public_stop = listeners_stop.clone();
        listeners.spawn(async move {
            Connections::new(engine).serve(public, public_routes, public_stop).await;
            Listener::Public
        });
        let internal_routes = internal::routes::router(door_store.pool().clone());
        let internal_stop = listeners_stop.clone().cancelled_owned();
        listeners.spawn(async move {
            let served =
                axum::serve(internal, internal_routes).with_graceful_shutdown(internal_stop).await;
            if let Err(error) = served {
                tracing::error!(%error, "the internal listener failed");
            }
            Listener::Internal
        });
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
                    Some(Ok(listener)) => break Err(RunError::ListenerEnded(listener)),
                    Some(Err(_)) => break Err(RunError::ListenerPanicked),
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

    #[test]
    fn the_unbound_registry_declares_nothing() {
        let json = Json::parse(Service::UNBOUND_REGISTRY.as_bytes()).unwrap();

        let registry = Registry::load(&json).unwrap();

        assert_eq!(registry.types().len(), 0);
        assert_eq!(registry.commands().len(), 0);
    }
}

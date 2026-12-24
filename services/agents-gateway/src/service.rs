use std::io;
use std::net::SocketAddr;
use std::num::NonZeroUsize;
use std::sync::Arc;

use axum::Router;
use axum::http::HeaderName;
use sync_core::limits::ByteCount;
use sync_http::allowance::Allowance;
use sync_http::connections::Connections;
use sync_http::head::AddressSource;
use sync_server::threads::EngineThreads;
use tokio::net::TcpListener;
use tokio::signal::unix::{SignalKind, signal};
use tokio_util::sync::CancellationToken;

use crate::config::Config;
use crate::edge::Edge;
use crate::errors::StartError;
use crate::gateway::Gateway;
use crate::relay::Relay;
use crate::routes::health::Health;
use crate::routes::mcp::McpRoute;
use crate::routes::protected_resource::ProtectedResource;

// The gateway, started and bound.
pub struct Service {
    listener: TcpListener,
    routes: Router,
    engine: Arc<EngineThreads>,
}

impl Service {
    // Where the edge names a request's client.
    pub const CLIENT_ADDRESS: &str = "cf-connecting-ip";

    // What the bodies under way hold, and how much of that, and of the connections, one address may have: many people share a client's.
    pub const BODIES_HELD: ByteCount = ByteCount::new(32 * 1024 * 1024);
    pub const ADDRESS_HELD: ByteCount = ByteCount::new(8 * 1024 * 1024);
    pub const ADDRESS_EXCHANGES: usize = Connections::OPEN / 4;

    pub async fn start(config: &Config) -> Result<Self, StartError> {
        // The library's connections come with an engine, which here has no work: a thread that sleeps.
        let engine = Arc::new(EngineThreads::new(NonZeroUsize::MIN).map_err(StartError::Threads)?);
        let bodies = Allowance::new(Self::BODIES_HELD, engine.workers()).beside(
            Self::BODIES_HELD,
            Self::ADDRESS_HELD,
            Self::ADDRESS_EXCHANGES,
        );
        let addresses = AddressSource::Edge(HeaderName::from_static(Self::CLIENT_ADDRESS));

        let relay = Relay::new(config.reach()).map_err(StartError::Client)?;
        let gateway = Gateway::new(config.products().clone(), relay);
        let mcp = McpRoute::new(
            gateway,
            Arc::new(bodies),
            addresses.clone(),
            config.api_url(),
        );
        let metadata = ProtectedResource::new(config.api_url().clone());
        let edge = Edge::new(config.origins().clone(), addresses);
        let routes = edge.wrap(mcp.router().merge(metadata.router())).merge(Health::router());

        let address = config.address();
        let listener = TcpListener::bind(address.as_str()).await;
        let listener = listener.map_err(|error| StartError::Bind {
            address: address.clone(),
            error,
        })?;

        Ok(Self {
            listener,
            routes,
            engine,
        })
    }

    // Starts and serves until SIGTERM or SIGINT; what is under way then has a few seconds.
    pub async fn run(config: &Config) -> Result<(), StartError> {
        let mut terminate = signal(SignalKind::terminate()).map_err(StartError::Signals)?;
        let mut interrupt = signal(SignalKind::interrupt()).map_err(StartError::Signals)?;
        let stop = CancellationToken::new();
        let signalled = stop.clone();
        tokio::spawn(async move {
            tokio::select! {
                _ = terminate.recv() => {}
                _ = interrupt.recv() => {}
            }
            tracing::info!("the gateway is asked to stop");
            signalled.cancel();
        });

        let service = Self::start(config).await?;
        tracing::info!("the gateway serves");
        service.serve(stop).await;
        tracing::info!("the gateway stopped");
        Ok(())
    }

    pub fn address(&self) -> Result<SocketAddr, io::Error> {
        self.listener.local_addr()
    }

    pub async fn serve(self, stop: CancellationToken) {
        Connections::new(self.engine).serve(self.listener, self.routes, stop).await;
    }
}

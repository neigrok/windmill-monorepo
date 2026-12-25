use std::io;
use std::net::SocketAddr;
use std::num::NonZeroUsize;
use std::sync::Arc;

use axum::Router;
use axum::http::HeaderName;
use sync_core::limits::ByteCount;
use sync_http::allowance::Allowance;
use sync_http::connections::{ConnectionLimits, Connections};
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

    // More than the library gives a listener: the gateway's exchanges and heads are small, and an agent that is closed may not come back.
    pub const OPEN: usize = 1_024;

    // What the exchanges under way hold. An address may have a quarter of it and of the connections: many people share a client's.
    pub const HELD: ByteCount = ByteCount::new(128 * 1024 * 1024);
    pub const ADDRESS_HELD: ByteCount = ByteCount::new(Self::HELD.get() / 4);
    pub const ADDRESS_EXCHANGES: usize = Self::OPEN / 4;

    // The longest head of a request, and how much of its body or its answer is under way in the connection at once: an agent's head is a bearer and a few short lines.
    pub const HEAD: ByteCount = ByteCount::new(16 * 1024);

    pub async fn start(config: &Config) -> Result<Self, StartError> {
        // The library's connections come with an engine, which here has no work: a thread that sleeps.
        let engine = Arc::new(EngineThreads::new(NonZeroUsize::MIN).map_err(StartError::Threads)?);
        let exchanges = Allowance::new(Self::HELD, engine.workers()).beside(
            Self::HELD,
            Self::ADDRESS_HELD,
            Self::ADDRESS_EXCHANGES,
        );
        let addresses = AddressSource::Edge(HeaderName::from_static(Self::CLIENT_ADDRESS));

        let gateway = Gateway::new(config.products().clone(), Relay::new(config.waits()));
        let mcp = McpRoute::new(
            gateway,
            Arc::new(exchanges),
            addresses.clone(),
            config.api_url(),
            config.waits(),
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
        let limits = ConnectionLimits::new().with_open(Self::OPEN).with_head(Self::HEAD);
        let connections = Connections::new(self.engine).with_limits(limits);
        connections.serve(self.listener, self.routes, stop).await;
    }
}

use std::io;
use std::net::SocketAddr;
use std::num::NonZeroUsize;
use std::sync::Arc;

use actions::action::Workbench;
use axum::Router;
use axum::http::HeaderName;
use domain::tool_scope::McpResource;
use service_process::environment::ListenAddress;
use service_process::rate_limit::RateLimit;
use service_web::cors::Cors;
use service_web::public_layer::PublicLayer;
use storage::database::Database;
use sync_http::connections::Connections;
use sync_http::head::AddressSource;
use sync_server::threads::EngineThreads;
use tokio::net::TcpListener;
use tokio::signal::unix::{SignalKind, signal};
use tokio_util::sync::CancellationToken;
use vendors::amplitude::Amplitude;
use vendors::apple::Apple;
use vendors::google::Google;
use vendors::product_doors::ProductClient;
use vendors::resend::Resend;
use vendors::system::System;

use crate::ai_access::AiAccess;
use crate::app::App;
use crate::apple_revokes::AppleRevokes;
use crate::errors::StartError;
use crate::event_teller::{EventTeller, UntoldEvents};
use crate::internal;
use crate::internal::routes::InternalApp;
use crate::limits::DoorLimits;
use crate::owed_calls::OwedCalls;
use crate::page_policy::PagePolicy;
use crate::routes;
use crate::settings::Settings;
use crate::sweep::Sweep;
use crate::upkeep::Upkeep;
use crate::windmill_one::WindmillOne;

// The service, its database migrated and its listeners bound: one for the edge, one for the product services.
pub struct Service {
    database: Database,
    listener: TcpListener,
    routes: Router,
    internal_listener: TcpListener,
    internal_routes: Router,
    engine: Arc<EngineThreads>,
    owed_calls: OwedCalls,
    // None where Apple opens no door.
    apple_revokes: Option<AppleRevokes>,
    upkeep: Upkeep,
    windmill_one: Option<Arc<WindmillOne>>,
    event_teller: Option<Arc<EventTeller>>,
    untold_events: Option<UntoldEvents>,
}

impl Service {
    // Where the edge names a request's client.
    pub const CLIENT_ADDRESS: &str = "cf-connecting-ip";
    pub const DATABASE_CONNECTIONS: u32 = 16;
    // Where the agents' gateway answers, beside the service at one origin.
    pub const MCP_PATH: &str = "/mcp";

    pub async fn start(settings: Settings) -> Result<Self, StartError> {
        // The library's connections come with an engine, which here has no work: a thread that sleeps.
        let engine = Arc::new(EngineThreads::new(NonZeroUsize::MIN).map_err(StartError::Threads)?);
        let addresses = AddressSource::Edge(HeaderName::from_static(Self::CLIENT_ADDRESS));

        let database = Database::open(settings.database, Self::DATABASE_CONNECTIONS).await;
        let database = database.map_err(StartError::Store)?;
        database.migrate().await.map_err(StartError::Migrate)?;

        let api_origin = settings.api_url.origin().ascii_serialization();
        let mcp = Arc::new(McpResource::new(format!("{api_origin}{}", Self::MCP_PATH)));
        let workbench = Workbench {
            database: database.clone(),
            clock: Arc::new(System),
            mint: Arc::new(System),
        };
        let owners = Arc::new(settings.owners);
        let ai = Arc::new(AiAccess::new(settings.passes, settings.signed_out));
        let internal_app = InternalApp {
            workbench: workbench.clone(),
            mcp: mcp.clone(),
            owners: Arc::clone(&owners),
            ai: Arc::clone(&ai),
            askers: Arc::new(settings.askers),
        };
        let doors = ProductClient::new(settings.products).map_err(StartError::Client)?;
        let doors = Arc::new(doors);
        let owed_calls = OwedCalls::new(workbench.clone(), Arc::clone(&doors));
        let apple = settings.apple.map(Apple::new).transpose().map_err(StartError::Client)?;
        let apple = apple.map(Arc::new);
        let apple_revokes = apple.clone().map(|apple| AppleRevokes::new(workbench.clone(), apple));
        let upkeep = Upkeep::new(workbench.clone(), settings.retention);
        let windmill_one = settings
            .windmill_one
            .map(|addresses| WindmillOne::new(workbench.clone(), addresses))
            .transpose()
            .map_err(StartError::Client)?
            .map(Arc::new);
        if windmill_one.is_none() {
            tracing::warn!(
                "no ledger of subscriptions is followed, so nobody can buy Windmill One"
            );
        }
        let analytics = settings.analytics.map(Amplitude::new).transpose();
        let analytics = analytics.map_err(StartError::Client)?.map(Arc::new);
        let event_teller = analytics.clone().map(EventTeller::new).map(Arc::new);
        let untold_events =
            analytics.map(|analytics| UntoldEvents::new(workbench.clone(), analytics));
        let app = App {
            workbench,
            doors,
            owed_calls: owed_calls.clone(),
            postman: Arc::new(Resend::new(settings.mail).map_err(StartError::Client)?),
            reviewer: settings.reviewer,
            apple,
            serves_apple_tokens: settings.serves_apple_tokens,
            google: settings.google.map(Google::new).transpose().map_err(StartError::Client)?,
            restore_keys: settings.restore_keys.map(Arc::new),
            pages: PagePolicy::new(settings.origins.clone()),
            app_origin: settings.origins.app().as_str().to_owned(),
            mcp,
            api_origin,
            cookies: settings.cookies,
            limits: DoorLimits::new(),
            addresses: addresses.clone(),
            owners,
            ai,
            event_teller: event_teller.clone(),
            paid_line: settings.paid_line,
            windmill_one: windmill_one.clone(),
        };
        let cors = Cors::new(settings.origins);
        let layer = PublicLayer::new(App::NAME, cors, RateLimit::new(), addresses);
        let routes = layer.wrap(routes::router(Arc::new(app)));

        Ok(Self {
            database,
            listener: Self::bind(settings.address).await?,
            routes,
            internal_listener: Self::bind(settings.internal_address).await?,
            internal_routes: internal::routes::router(internal_app),
            engine,
            owed_calls,
            apple_revokes,
            upkeep,
            windmill_one,
            event_teller,
            untold_events,
        })
    }

    async fn bind(address: ListenAddress) -> Result<TcpListener, StartError> {
        let listener = TcpListener::bind(address.as_str()).await;
        listener.map_err(|error| StartError::Bind { address, error })
    }

    // Starts and serves until SIGTERM or SIGINT; what is under way then has a few seconds.
    pub async fn run(settings: Settings) -> Result<(), StartError> {
        let mut terminate = signal(SignalKind::terminate()).map_err(StartError::Signals)?;
        let mut interrupt = signal(SignalKind::interrupt()).map_err(StartError::Signals)?;
        let stop = CancellationToken::new();
        let signalled = stop.clone();
        tokio::spawn(async move {
            tokio::select! {
                _ = terminate.recv() => {}
                _ = interrupt.recv() => {}
            }
            tracing::info!("the accounts service is asked to stop");
            signalled.cancel();
        });

        let service = Self::start(settings).await?;
        tracing::info!("the accounts service serves");
        service.serve(stop).await;
        tracing::info!("the accounts service stopped");
        Ok(())
    }

    pub fn address(&self) -> Result<SocketAddr, io::Error> {
        self.listener.local_addr()
    }

    pub async fn serve(self, stop: CancellationToken) {
        let public = Connections::new(self.engine.clone());
        let internal = Connections::new(self.engine);
        tokio::join!(
            public.serve(self.listener, self.routes, stop.clone()),
            internal.serve(self.internal_listener, self.internal_routes, stop.clone()),
            self.owed_calls.sweep(stop.clone()),
            self.upkeep.sweep(stop.clone()),
            async {
                if let Some(revokes) = self.apple_revokes {
                    revokes.sweep(stop.clone()).await;
                }
            },
            async {
                if let Some(teller) = &self.event_teller {
                    teller.run(stop.clone()).await;
                }
            },
            async {
                if let Some(untold_events) = self.untold_events {
                    untold_events.sweep(stop.clone()).await;
                }
            },
            async {
                if let Some(windmill_one) = &self.windmill_one {
                    windmill_one.run(stop.clone()).await;
                }
            },
        );
        self.database.close().await;
    }
}

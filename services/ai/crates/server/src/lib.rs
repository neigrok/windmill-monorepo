pub mod admission;
pub mod config;
pub mod doors;
pub mod guards;
pub mod ledger;
pub mod listeners;
pub mod live;
pub mod pass;
pub mod pictures;
pub mod policy;
pub mod refusals;
pub mod results;
pub mod telemetry;
pub mod text;
pub mod wire;

use ai_domain::{Principal, StaticCode};
use ai_providers::{Anthropic, LiveClient};
use ai_storage::Ledger;
use axum::{
    Router, middleware,
    routing::{get, post, put},
};
use config::{ANSWERS_TOTAL, CALLS_IN_FLIGHT_MAX, Config, LIVE_SESSIONS_MAX};
use doors::{Logged, health, internal, public, request_log};
use guards::{Arrivals, Rates};
use pictures::Pictures;
use policy::Policy;
use refusals::{Refusal, RefusalCounts};
use results::Results;
use std::{
    collections::HashSet,
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};
use telemetry::ProviderHealth;
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;

pub struct Service {
    pub config: Arc<Config>,
    pub ledger: Ledger,
    pub policy: Arc<Policy>,
    pub text: Option<Arc<Anthropic>>,
    pub live: Option<Arc<LiveClient>>,
    pub results: Results,
    pub pictures: Pictures,
    pub rates: Rates,
    pub arrivals: Arrivals,
    pub refusal_counts: RefusalCounts,
    pub provider_health: ProviderHealth,
    pub calls: Arc<Semaphore>,
    pub answers: Arc<Semaphore>,
    pub sessions: Arc<Semaphore>,
    pub active: Mutex<HashSet<i64>>,
    pub drain: CancellationToken,
    pub lifecycle: tokio::sync::Mutex<()>,
    pub clock: Arc<dyn Fn() -> i64 + Send + Sync>,
}

impl Service {
    pub fn new(
        config: Arc<Config>,
        ledger: Ledger,
        policy: Arc<Policy>,
        text: Option<Arc<Anthropic>>,
        live: Option<Arc<LiveClient>>,
        clock: Arc<dyn Fn() -> i64 + Send + Sync>,
    ) -> Self {
        Self {
            config,
            ledger,
            policy,
            text,
            live,
            results: Results::default(),
            pictures: Pictures::default(),
            rates: Rates::default(),
            arrivals: Arrivals::default(),
            refusal_counts: RefusalCounts::default(),
            provider_health: ProviderHealth::default(),
            calls: Arc::new(Semaphore::new(CALLS_IN_FLIGHT_MAX)),
            answers: Arc::new(Semaphore::new(ANSWERS_TOTAL)),
            sessions: Arc::new(Semaphore::new(LIVE_SESSIONS_MAX)),
            active: Mutex::default(),
            drain: CancellationToken::new(),
            lifecycle: tokio::sync::Mutex::new(()),
            clock,
        }
    }

    pub fn now(&self) -> i64 {
        (self.clock)()
    }
}

pub fn now() -> i64 {
    i64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis(),
    )
    .unwrap_or(i64::MAX)
}

pub fn principal_key(principal: &Principal) -> String {
    format!("{}:{}", principal.kind(), principal.id())
}

pub fn public_router(service: Arc<Service>) -> Router {
    Router::new()
        .route("/health", Logged::Ready.on(get(health)))
        .route("/v1/calls/{callId}/text", put(text::serve))
        .route("/v1/calls/{callId}/transcription", get(live::upgrade))
        .route(
            "/v1/calls/{callId}/result",
            Logged::Read.on(get(public::result)),
        )
        .route("/v1/calls/{callId}", Logged::Read.on(get(public::status)))
        .route("/v1/allowance", Logged::Read.on(get(public::allowance)))
        .route(
            "/v1/pictures/{pictureId}",
            Logged::Write {
                operation: pictures::PICTURE_UPLOAD,
                door: "public",
            }
            .on(put(pictures::upload)),
        )
        .fallback(|| async { Refusal::Code(StaticCode::CallUnknown) })
        .layer(middleware::from_fn_with_state(service.clone(), request_log))
        .with_state(service)
}

pub fn internal_router(service: Arc<Service>) -> Router {
    let write = |operation| Logged::Write {
        operation,
        door: "internal",
    };
    Router::new()
        .route("/health", Logged::Ready.on(get(health)))
        .route(
            "/internal/v1/grants/{reference}",
            write(internal::GRANT_FUND).on(put(internal::fund)),
        )
        .route(
            "/internal/v1/grants/{reference}/close",
            write(internal::GRANT_CLOSE).on(post(internal::close)),
        )
        .route(
            "/internal/v1/grants/{reference}/reopen",
            write(internal::GRANT_REOPEN).on(post(internal::reopen)),
        )
        .route(
            "/internal/v1/principals/{kind}/{id}",
            Logged::Read.on(get(internal::principal)),
        )
        .route("/internal/v1/calls", Logged::Read.on(get(internal::calls)))
        .route(
            "/internal/v1/calls/{id}",
            Logged::Read.on(get(internal::call)),
        )
        .route(
            "/internal/v1/calls/{id}/correct",
            write(internal::CALL_CORRECT).on(post(internal::correct)),
        )
        .route(
            "/internal/v1/budgets",
            Logged::Read.on(get(internal::budgets)),
        )
        .layer(middleware::from_fn_with_state(service.clone(), request_log))
        .with_state(service)
}

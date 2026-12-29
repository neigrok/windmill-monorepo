use std::sync::Arc;

use actions::action::Workbench;
use axum::Router;
use axum::middleware;
use axum::routing::{get, post, put};
use domain::account::Owners;
use domain::tool_scope::McpResource;

use crate::ai_access::AiAccess;
use crate::internal::askers::Askers;
use crate::request_line::RequestLine;

pub mod health;
pub mod record_replica;
pub mod resolve_credential;
pub mod sign_background_pass;

// What the doors of the product services share.
#[derive(Clone)]
pub struct InternalApp {
    pub workbench: Workbench,
    pub mcp: Arc<McpResource>,
    pub owners: Arc<Owners>,
    pub askers: Arc<Askers>,
    pub ai: Arc<AiAccess>,
}

// The routes of a listener the outside cannot reach.
pub fn router(app: InternalApp) -> Router {
    Router::new()
        .route(
            "/internal/credentials/resolve",
            post(resolve_credential::resolve_credential),
        )
        .route(
            "/internal/sessions/{session}/replicas/{product}",
            put(record_replica::record_replica),
        )
        .route(
            "/internal/ai-passes",
            post(sign_background_pass::sign_background_pass),
        )
        .route_layer(middleware::from_fn_with_state(
            RequestLine::INTERNAL,
            RequestLine::log,
        ))
        .route("/health", get(health::health))
        .with_state(app)
}

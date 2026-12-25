use std::sync::Arc;

use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{Value, json};
use service_process::environment::WebOrigin;

use crate::routes::mcp::McpRoute;

// The metadata a client reads to sign in (RFC 9728). It names no scopes, so a client asks for none and the person is offered all.
pub struct ProtectedResource {
    api_url: WebOrigin,
}

impl ProtectedResource {
    pub const PATH: &str = "/.well-known/oauth-protected-resource/mcp";

    pub fn new(api_url: WebOrigin) -> Self {
        Self { api_url }
    }

    pub fn router(self) -> Router {
        Router::new().route(Self::PATH, get(Self::get)).with_state(Arc::new(self))
    }

    pub async fn get(State(metadata): State<Arc<Self>>) -> Json<Value> {
        let api_url = metadata.api_url.as_str();
        Json(json!({
            "resource": format!("{api_url}{}", McpRoute::PATH),
            "authorization_servers": [api_url],
            "bearer_methods_supported": ["header"],
        }))
    }
}

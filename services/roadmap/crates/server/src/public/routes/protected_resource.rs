use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use domain::plans::planned::Grant;
use serde_json::{Value, json};

use crate::public::routes::ServedMcp;

// The protected-resource metadata MCP clients probe first (RFC 9728 §3.1): the C++ backend issues the tokens.
pub struct ProtectedResource {
    api_url: String,
}

impl ProtectedResource {
    pub const PATH: &str = "/.well-known/oauth-protected-resource/roadmap/mcp";

    pub fn new(api_url: &str) -> Self {
        Self {
            api_url: api_url.to_owned(),
        }
    }

    // Where a 401's challenge sends the client.
    pub fn metadata_url(&self) -> String {
        format!("{}{}", self.api_url, Self::PATH)
    }

    pub async fn get(State(metadata): State<Arc<Self>>) -> Json<Value> {
        let scopes: Vec<&str> = Grant::all().into_iter().map(Grant::scope).collect();

        Json(json!({
            "resource": format!("{}{}", metadata.api_url, ServedMcp::PATH),
            "authorization_servers": [metadata.api_url],
            "bearer_methods_supported": ["header"],
            "scopes_supported": scopes,
        }))
    }
}

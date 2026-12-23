use std::sync::Arc;

use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{Value, json};

use crate::product::Product;

// The protected-resource metadata MCP clients probe first (RFC 9728): the platform issues the tokens.
pub struct ProtectedResource {
    product: Product,
    api_url: String,
    grants: Vec<&'static str>,
}

impl ProtectedResource {
    pub fn new(product: Product, api_url: &str, grants: &[&'static str]) -> Self {
        Self {
            product,
            api_url: api_url.to_owned(),
            grants: grants.to_vec(),
        }
    }

    // Where a 401's challenge sends the client.
    pub fn metadata_url(&self) -> String {
        format!("{}{}", self.api_url, self.product.mcp_metadata_path())
    }

    pub fn router(self) -> Router {
        let path = self.product.mcp_metadata_path();
        Router::new().route(&path, get(Self::get)).with_state(Arc::new(self))
    }

    pub async fn get(State(metadata): State<Arc<Self>>) -> Json<Value> {
        Json(json!({
            "resource": format!("{}{}", metadata.api_url, metadata.product.mcp_path()),
            "authorization_servers": [metadata.api_url],
            "bearer_methods_supported": ["header"],
            "scopes_supported": metadata.grants,
        }))
    }
}

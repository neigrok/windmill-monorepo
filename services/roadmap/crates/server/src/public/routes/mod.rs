pub mod mcp;
pub mod protected_resource;

use std::sync::Arc;

use actions::reads::StoreReads;
use axum::Router;
use axum::routing::{get, post};
use sync_postgres::store::PgStore;

use crate::credentials::cache::CredentialCache;
use crate::credentials::platform::PlatformCredentials;
use crate::public::routes::mcp::McpRoute;
use crate::public::routes::protected_resource::ProtectedResource;

// MCP over the service's store and the platform's credentials, as the service serves it.
pub type ServedMcp = McpRoute<StoreReads<PgStore>, CredentialCache<PlatformCredentials>>;

// The routes this service serves beside the sync doors: MCP and its discovery (roadmap-service.md §7.1).
pub fn router(mcp: Arc<ServedMcp>, protected_resource: Arc<ProtectedResource>) -> Router {
    let mcp_routes = Router::new()
        .route(
            ServedMcp::PATH,
            post(ServedMcp::post)
                .get(ServedMcp::get)
                .delete(ServedMcp::delete)
                .options(ServedMcp::preflight),
        )
        .with_state(mcp);
    let discovery = Router::new()
        .route(ProtectedResource::PATH, get(ProtectedResource::get))
        .with_state(protected_resource);

    mcp_routes.merge(discovery)
}

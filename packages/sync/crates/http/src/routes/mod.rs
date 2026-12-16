pub mod hello;
pub mod live;
pub mod pull;
pub mod push;

use std::sync::Arc;

use axum::Router;
use axum::http::StatusCode;
use axum::http::header::ALLOW;
use axum::routing::{get, post};

use crate::actions::Actions;
use crate::doors::Doors;
use crate::routes::hello::hello;
use crate::routes::live::live;
use crate::routes::pull::pull;
use crate::routes::push::push;

// The sync endpoints, which a service nests under its own prefix and serves through `Connections`.
pub fn router<A: Actions>(doors: Doors<A>) -> Router {
    // A hello and an upgrade are asked for with GET alone: a HEAD would run a whole hello for a body no one
    // is sent, and becomes no socket.
    let only_get = || async { (StatusCode::METHOD_NOT_ALLOWED, [(ALLOW, "GET")]) };

    Router::new()
        .route(
            "/v1/sync/hello",
            get(hello::<A>).head(only_get).fallback(only_get),
        )
        .route(
            "/v1/sync/live",
            get(live::<A>).head(only_get).fallback(only_get),
        )
        .route("/v1/sync/push", post(push::<A>))
        .route("/v1/sync/pull", post(pull::<A>))
        .with_state(Arc::new(doors))
}

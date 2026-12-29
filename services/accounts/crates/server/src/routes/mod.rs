use std::sync::Arc;

use axum::Router;
use axum::middleware;
use axum::routing::{delete, get, post};

use crate::app::App;

pub mod end_other_sessions;
pub mod end_session;
pub mod list_sessions;
pub mod log_out;
pub mod magic_link;
pub mod me;
pub mod rename;
pub mod request_line;
pub mod verify;
pub mod verify_code;

pub fn router(app: Arc<App>) -> Router {
    Router::new()
        .route("/v1/auth/magic-link", post(magic_link::magic_link))
        .route("/v1/auth/verify", post(verify::verify))
        .route("/v1/auth/verify-code", post(verify_code::verify_code))
        .route("/v1/auth/logout", post(log_out::log_out))
        .route("/v1/me", get(me::me).patch(rename::rename))
        .route(
            "/v1/sessions",
            get(list_sessions::list_sessions).delete(end_other_sessions::end_other_sessions),
        )
        .route("/v1/sessions/{id}", delete(end_session::end_session))
        .route_layer(middleware::from_fn(request_line::request_line))
        .with_state(app)
}

use std::sync::Arc;

use axum::Router;
use axum::middleware;
use axum::routing::{delete, get, post};

use crate::app::App;

pub mod apple;
pub mod apple_native;
pub mod create_apple_account;
pub mod end_other_sessions;
pub mod end_session;
pub mod google_callback;
pub mod google_start;
pub mod list_sessions;
pub mod log_out;
pub mod magic_link;
pub mod me;
pub mod remove_apple;
pub mod rename;
pub mod request_line;
pub mod verify;
pub mod verify_code;

pub fn router(app: Arc<App>) -> Router {
    Router::new()
        .route("/v1/auth/magic-link", post(magic_link::magic_link))
        .route("/v1/auth/verify", post(verify::verify))
        .route("/v1/auth/verify-code", post(verify_code::verify_code))
        .route("/v1/auth/apple", post(apple::apple))
        .route("/v1/auth/apple/native", post(apple_native::apple_native))
        .route(
            "/v1/auth/apple/create",
            post(create_apple_account::create_apple_account),
        )
        .route("/v1/auth/google/start", get(google_start::google_start))
        .route(
            "/v1/auth/google/callback",
            get(google_callback::google_callback),
        )
        .route("/v1/auth/logout", post(log_out::log_out))
        .route("/v1/me", get(me::me).patch(rename::rename))
        .route(
            "/v1/me/sign-in-methods/apple",
            delete(remove_apple::remove_apple),
        )
        .route(
            "/v1/sessions",
            get(list_sessions::list_sessions).delete(end_other_sessions::end_other_sessions),
        )
        .route("/v1/sessions/{id}", delete(end_session::end_session))
        .route_layer(middleware::from_fn(request_line::request_line))
        .with_state(app)
}

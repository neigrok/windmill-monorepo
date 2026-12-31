use std::sync::Arc;

use axum::Router;
use axum::http::header::CACHE_CONTROL;
use axum::middleware;
use axum::response::Response;
use axum::routing::{delete, get, post, put};

use crate::app::App;
use crate::request_line::RequestLine;

pub mod answer_ai_feature;
pub mod apple;
pub mod apple_browser;
pub mod apple_browser_return;
pub mod apple_browser_start;
pub mod apple_native;
pub mod authorize;
pub mod bind_installation;
pub mod claim_purchase;
pub mod close_account;
pub mod create_apple_account;
pub mod decide_consent;
pub mod end_agent_key;
pub mod end_connection;
pub mod end_other_sessions;
pub mod end_session;
pub mod enter_by_restore_key;
pub mod google_callback;
pub mod google_native;
pub mod google_nonce;
pub mod google_start;
pub mod issue_installation;
pub mod issue_tokens;
pub mod keep_restore_key;
pub mod list_agent_keys;
pub mod list_connections;
pub mod list_sessions;
pub mod log_out;
pub mod magic_link;
pub mod me;
pub mod mint_agent_key;
pub mod mint_restore_challenge;
pub mod oauth_metadata;
pub mod read_ai_answers;
pub mod read_client;
pub mod read_installation;
pub mod read_subscription;
pub mod record_events;
pub mod register_client;
pub mod remove_apple;
pub mod remove_google;
pub mod rename;
pub mod send_feedback;
pub mod sign_pass;
pub mod verify;
pub mod verify_code;

pub fn router(app: Arc<App>) -> Router {
    // An agent looks under either name, and under either with the path it connects to.
    let documents = [
        "/.well-known/oauth-authorization-server",
        "/.well-known/oauth-authorization-server/mcp",
        "/.well-known/openid-configuration",
        "/.well-known/openid-configuration/mcp",
    ];
    let metadata = documents.into_iter().fold(Router::new(), |routes, document| {
        routes.route(document, get(oauth_metadata::oauth_metadata))
    });

    // Whom a pass or an answer is for is kept by no cache on its way, and neither is a refusal.
    let ai = Router::new()
        .route("/v1/me/ai-services", get(read_ai_answers::read_ai_answers))
        .route(
            "/v1/me/ai-services/{feature}",
            put(answer_ai_feature::answer_ai_feature),
        )
        .route(
            "/v1/ai/installations",
            post(issue_installation::issue_installation),
        )
        .route(
            "/v1/ai/installations/current",
            get(read_installation::read_installation),
        )
        .route(
            "/v1/ai/installations/bind",
            post(bind_installation::bind_installation),
        )
        .route("/v1/ai/passes", post(sign_pass::sign_pass))
        .layer(middleware::map_response(|answer: Response| async {
            ([(CACHE_CONTROL, "no-store")], answer)
        }));

    Router::new()
        .route("/v1/auth/magic-link", post(magic_link::magic_link))
        .route("/v1/auth/verify", post(verify::verify))
        .route("/v1/auth/verify-code", post(verify_code::verify_code))
        .route("/v1/auth/apple", post(apple::apple))
        .route("/v1/auth/apple/native", post(apple_native::apple_native))
        .route("/v1/auth/apple/browser", post(apple_browser::apple_browser))
        .route(
            "/v1/auth/apple/browser/start",
            get(apple_browser_start::apple_browser_start),
        )
        .route(
            "/v1/auth/apple/browser/return",
            post(apple_browser_return::apple_browser_return),
        )
        .route(
            "/v1/auth/apple/create",
            post(create_apple_account::create_apple_account),
        )
        .route("/v1/auth/google/start", get(google_start::google_start))
        .route(
            "/v1/auth/google/callback",
            get(google_callback::google_callback),
        )
        .route("/v1/auth/google/nonce", post(google_nonce::google_nonce))
        .route("/v1/auth/google/native", post(google_native::google_native))
        .route(
            "/v1/me/sign-in-methods/google",
            delete(remove_google::remove_google),
        )
        .route(
            "/v1/auth/restore/challenge",
            post(mint_restore_challenge::mint_restore_challenge),
        )
        .route(
            "/v1/auth/restore",
            post(enter_by_restore_key::enter_by_restore_key),
        )
        .route(
            "/v1/me/restore-key",
            put(keep_restore_key::keep_restore_key),
        )
        .route("/v1/auth/logout", post(log_out::log_out))
        .route(
            "/v1/me",
            get(me::me).patch(rename::rename).delete(close_account::close_account),
        )
        .route(
            "/v1/me/sign-in-methods/apple",
            delete(remove_apple::remove_apple),
        )
        .route(
            "/v1/sessions",
            get(list_sessions::list_sessions).delete(end_other_sessions::end_other_sessions),
        )
        .route("/v1/sessions/{id}", delete(end_session::end_session))
        .route(
            "/v1/mcp-keys",
            post(mint_agent_key::mint_agent_key).get(list_agent_keys::list_agent_keys),
        )
        .route("/v1/mcp-keys/{id}", delete(end_agent_key::end_agent_key))
        .route("/oauth/register", post(register_client::register_client))
        .route("/oauth/authorize", get(authorize::authorize))
        .route("/oauth/token", post(issue_tokens::issue_tokens))
        .route("/v1/oauth/client", get(read_client::read_client))
        .route("/v1/oauth/decision", post(decide_consent::decide_consent))
        .route("/v1/oauth/grants", get(list_connections::list_connections))
        .route(
            "/v1/oauth/grants/{client}",
            delete(end_connection::end_connection),
        )
        .route(
            "/v1/subscription",
            get(read_subscription::read_subscription),
        )
        .route(
            "/v1/subscription/app-store/claims",
            post(claim_purchase::claim_purchase),
        )
        .route("/v1/events", post(record_events::record_events))
        .route("/v1/feedback", post(send_feedback::send_feedback))
        .merge(ai)
        .merge(metadata)
        .route_layer(middleware::from_fn_with_state(
            RequestLine::PUBLIC,
            RequestLine::log,
        ))
        .with_state(app)
}

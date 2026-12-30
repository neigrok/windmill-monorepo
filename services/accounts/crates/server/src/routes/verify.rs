use std::sync::Arc;

use actions::action::Action;
use actions::verify_link::{SignInOutcome, TypedLink, VerifyLink};
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use domain::secrets::{Digest, Token};

use crate::app::App;
use crate::caller::Sent;
use crate::errors::ApiError;
use crate::schemas::{Fields, SignedInOut, VerifyIn};

pub async fn verify(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Fields(typed): Fields<VerifyIn>,
) -> Result<Response, ApiError> {
    let token = typed.token.filter(|token| !token.is_empty());
    let token = token.ok_or(ApiError::refused(
        StatusCode::BAD_REQUEST,
        "bad_request",
        "Missing token",
    ))?;

    let link = TypedLink {
        link: Digest::new(&token),
        user_agent: Sent::new(&headers).user_agent(),
    };
    match VerifyLink::new(app.workbench.clone()).run(&link).await? {
        SignInOutcome::SignedIn {
            account,
            token,
            fork_source,
        } => {
            let forked_tree = match fork_source {
                Some(source) => app.owed_calls.plant(account.id(), &source).await,
                None => None,
            };
            let transport = typed.session_transport.as_deref();
            let body = SignedInOut {
                forked_tree,
                ..SignedInOut::new(&account, &token, transport)
            };
            Ok(signed_in(&app, &token, body))
        }
        SignInOutcome::Refused => {
            Err(
                ApiError::refused(StatusCode::GONE, "expired", "That link has expired")
                    .with_detail("Links work once and last 15 minutes."),
            )
        }
        SignInOutcome::Erasing => Err(ApiError::erasing()),
    }
}

// The session goes in the cookie, whatever the body says of it.
pub fn signed_in(app: &App, token: &Token, body: SignedInOut) -> Response {
    let mut response = Json(body).into_response();
    app.cookies.set_session(response.headers_mut(), token);
    response
}

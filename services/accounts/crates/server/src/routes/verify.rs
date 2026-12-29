use std::sync::Arc;

use actions::action::Action;
use actions::verify_link::{SignInOutcome, TypedLink, VerifyLink};
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use domain::account::Account;
use domain::secrets::{Digest, Token};

use crate::app::App;
use crate::caller::Sent;
use crate::errors::ApiError;
use crate::schemas::{Fields, SignedInOut, UserOut, VerifyIn};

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
        SignInOutcome::SignedIn { account, token } => Ok(signed_in(
            &app,
            &account,
            &token,
            typed.session_transport.as_deref(),
            None,
        )),
        SignInOutcome::Refused => {
            Err(
                ApiError::refused(StatusCode::GONE, "expired", "That link has expired")
                    .with_detail("Links work once and last 15 minutes."),
            )
        }
        SignInOutcome::Erasing => Err(ApiError::erasing()),
    }
}

// The session goes in the cookie, and in the body too for an app that keeps it itself.
pub fn signed_in(
    app: &App,
    account: &Account,
    token: &Token,
    transport: Option<&str>,
    apple_attached: Option<bool>,
) -> Response {
    let body = SignedInOut {
        user: UserOut::from(account),
        session: (transport == Some("bearer")).then(|| token.as_str().to_owned()),
        apple_attached,
    };

    let mut response = Json(body).into_response();
    app.cookies.set_session(response.headers_mut(), token);
    response
}

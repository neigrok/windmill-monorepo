use std::sync::Arc;

use actions::action::Action;
use actions::verify_code::{TypedCode, VerifyCode};
use actions::verify_link::SignInOutcome;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use domain::account::Email;

use crate::app::App;
use crate::caller::{Client, Sent};
use crate::errors::ApiError;
use crate::routes::verify::signed_in;
use crate::schemas::{Fields, VerifyCodeIn};

pub async fn verify_code(
    State(app): State<Arc<App>>,
    Client(client): Client,
    headers: HeaderMap,
    Fields(typed): Fields<VerifyCodeIn>,
) -> Result<Response, ApiError> {
    if !app.limits.admits_code(client) {
        return Err(ApiError::rate_limited("rate limited"));
    }

    let email = typed.email.filter(|email| !email.is_empty());
    let code = typed.code.filter(|code| !code.is_empty());
    let (Some(email), Some(code)) = (email, code) else {
        return Err(ApiError::refused(
            StatusCode::BAD_REQUEST,
            "bad_request",
            "Missing code",
        ));
    };

    // Every refusal reads the same, so none tells which addresses have an account or a mail.
    let refused = ApiError::refused(StatusCode::GONE, "expired", "That code didn't work")
        .with_detail("Check the digits, or send a fresh one.");
    let Some(email) = Email::parse(&email) else {
        return Err(refused);
    };
    let typed_code = TypedCode {
        email,
        code,
        user_agent: Sent::new(&headers).user_agent(),
    };
    match VerifyCode::new(app.workbench.clone()).run(&typed_code).await? {
        SignInOutcome::SignedIn { account, token } => Ok(signed_in(
            &app,
            &account,
            &token,
            typed.session_transport.as_deref(),
        )),
        SignInOutcome::Refused => Err(refused),
        SignInOutcome::Erasing => Err(ApiError::erasing()),
    }
}

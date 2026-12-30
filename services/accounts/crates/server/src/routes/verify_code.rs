use std::sync::Arc;

use actions::action::Action;
use actions::attach_door_by_code::{AttachDoorByCode, TicketedCode, TicketedOutcome};
use actions::verify_code::{TypedCode, VerifyCode};
use actions::verify_link::SignInOutcome;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use domain::account::Email;
use domain::door::Provider;
use domain::secrets::Digest;

use crate::app::App;
use crate::caller::{Client, Sent};
use crate::errors::ApiError;
use crate::routes::verify::signed_in;
use crate::schemas::{Fields, SignedInOut, VerifyCodeIn};

pub async fn verify_code(
    State(app): State<Arc<App>>,
    Client(client): Client,
    headers: HeaderMap,
    Fields(typed): Fields<VerifyCodeIn>,
) -> Result<Response, ApiError> {
    if !app.limits.admits_code(client) {
        return Err(ApiError::rate_limited("rate limited"));
    }

    if typed.apple_ticket.is_some() {
        return attach_apple(&app, &headers, typed).await;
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

    let Some(email) = Email::parse(&email) else {
        return Err(ApiError::code_refused());
    };
    let typed_code = TypedCode {
        email,
        code,
        user_agent: Sent::new(&headers).user_agent(),
    };
    match VerifyCode::new(app.workbench.clone()).run(&typed_code).await? {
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
        SignInOutcome::Refused => Err(ApiError::code_refused()),
        SignInOutcome::Erasing => Err(ApiError::erasing()),
    }
}

// The code proves the account a waiting Apple sign-in is for, which so gets its door.
async fn attach_apple(
    app: &App,
    headers: &HeaderMap,
    typed: VerifyCodeIn,
) -> Result<Response, ApiError> {
    app.pages.check_json(headers)?;

    let email = typed.email.as_deref().and_then(Email::parse);
    let request = TicketedCode {
        ticket: Digest::new(&typed.apple_ticket.unwrap_or_default()),
        typed: email.map(|email| TypedCode {
            email,
            code: typed.code.unwrap_or_default(),
            user_agent: Sent::new(headers).user_agent(),
        }),
    };
    let (account, token) = match AttachDoorByCode::new(app.workbench.clone()).run(&request).await? {
        TicketedOutcome::SignedIn { account, token } => (account, token),
        TicketedOutcome::TicketExpired => return Err(ApiError::apple_ticket_expired()),
        TicketedOutcome::CodeRefused => return Err(ApiError::code_refused()),
        TicketedOutcome::NoAccount => {
            let sentence = "No account at this email";
            return Err(ApiError::refused(
                StatusCode::NOT_FOUND,
                "no-account",
                sentence,
            ));
        }
        TicketedOutcome::Taken => return Err(ApiError::identity_taken(Provider::Apple)),
        TicketedOutcome::Erasing => return Err(ApiError::erasing()),
    };

    let body = SignedInOut {
        apple_attached: Some(true),
        ..SignedInOut::new(&account, &token, typed.session_transport.as_deref())
    };
    Ok(signed_in(app, &token, body))
}

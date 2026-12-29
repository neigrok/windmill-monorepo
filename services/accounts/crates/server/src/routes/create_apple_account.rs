use std::sync::Arc;

use actions::action::Action;
use actions::create_apple_account::{AnsweredTicket, CreateAppleAccount, TicketOutcome};
use actions::sign_in_by_provider::ProviderSignIn;
use axum::Json;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use domain::secrets::Digest;

use crate::app::App;
use crate::caller::Sent;
use crate::errors::ApiError;
use crate::schemas::{AppleSignInOut, Fields, TicketIn, UserOut};

pub async fn create_apple_account(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Fields(sent): Fields<TicketIn>,
) -> Result<Response, ApiError> {
    app.pages.check_json(&headers)?;

    let answered = AnsweredTicket {
        ticket: Digest::new(&sent.apple_ticket.unwrap_or_default()),
        user_agent: Sent::new(&headers).user_agent(),
    };
    match CreateAppleAccount::new(app.workbench.clone()).run(&answered).await? {
        TicketOutcome::SignedIn(sign_in) => Ok(signed_in_by_apple(&app, &sign_in)),
        TicketOutcome::Expired => Err(ApiError::apple_ticket_expired()),
        TicketOutcome::Taken => Err(ApiError::identity_taken()),
        TicketOutcome::Erasing => Err(ApiError::erasing()),
    }
}

pub fn signed_in_by_apple(app: &App, sign_in: &ProviderSignIn) -> Response {
    let body = AppleSignInOut {
        user: UserOut::from(&sign_in.account),
        session: sign_in.token.as_str().to_owned(),
        created: sign_in.is_new,
        private_email: sign_in.is_private,
    };

    let mut response = Json(body).into_response();
    app.cookies.set_session(response.headers_mut(), &sign_in.token);
    response
}

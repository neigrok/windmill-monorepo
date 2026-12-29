use std::sync::Arc;

use actions::action::Action;
use actions::create_apple_account::{AnsweredTicket, CreateAppleAccount, TicketOutcome};
use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Response;
use domain::door::Provider;
use domain::secrets::Digest;

use crate::app::App;
use crate::caller::Sent;
use crate::errors::ApiError;
use crate::identity_answer::answer_sign_in;
use crate::schemas::{Fields, TicketIn};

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
        TicketOutcome::SignedIn(sign_in) => Ok(answer_sign_in(&app, &sign_in)),
        TicketOutcome::Expired => Err(ApiError::apple_ticket_expired()),
        TicketOutcome::Taken => Err(ApiError::identity_taken(Provider::Apple)),
        TicketOutcome::Erasing => Err(ApiError::erasing()),
    }
}

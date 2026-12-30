use std::sync::Arc;

use actions::action::Action;
use actions::close_account::{AccountClosing, CloseAccount, ClosingOutcome};
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use domain::account::AccountId;
use uuid::Uuid;

use crate::app::App;
use crate::caller::Visitor;
use crate::errors::ApiError;
use crate::schemas::{CloseIn, ClosingOut, Fields};

// The account is named, so that a page left open does not close the one signed in since, and a repeat finds the close.
pub async fn close_account(
    State(app): State<Arc<App>>,
    Visitor(caller): Visitor,
    Fields(typed): Fields<CloseIn>,
) -> Result<Response, ApiError> {
    let named = typed.account.and_then(|account| Uuid::parse_str(&account).ok());
    let named = named.ok_or(ApiError::refused(
        StatusCode::BAD_REQUEST,
        "malformed",
        "name the account to close",
    ))?;

    let closing = AccountClosing {
        account: AccountId::new(named),
        caller,
    };
    let close = match CloseAccount::new(app.workbench.clone()).run(&closing).await? {
        ClosingOutcome::Closing(close) => close,
        ClosingOutcome::NobodySignedIn => {
            return Err(ApiError::unauthorized("sign in to close your account"));
        }
        ClosingOutcome::SomeoneElses => {
            return Err(ApiError::refused(
                StatusCode::CONFLICT,
                "account-mismatch",
                "the signed-in account changed; no account was closed",
            ));
        }
    };

    let mut response = Json(ClosingOut::from(close)).into_response();
    app.cookies.clear_session(response.headers_mut());
    Ok(response)
}

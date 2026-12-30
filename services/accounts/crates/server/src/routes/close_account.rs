use std::sync::Arc;

use actions::action::Action;
use actions::close_account::CloseAccount;
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};

use crate::app::App;
use crate::caller::Visitor;
use crate::errors::ApiError;
use crate::schemas::{CloseIn, ClosingOut, Fields};

const NOBODY: &str = "sign in to close your account";

// The account is named, so that a page left open does not close the one signed in since.
pub async fn close_account(
    State(app): State<Arc<App>>,
    visitor: Visitor,
    Fields(typed): Fields<CloseIn>,
) -> Result<Response, ApiError> {
    let account = visitor.signed_in(NOBODY)?.account().id();
    let named = typed.account.filter(|account| !account.is_empty());
    let named = named.ok_or(ApiError::refused(
        StatusCode::BAD_REQUEST,
        "malformed",
        "name the account to close",
    ))?;
    if named != account.uuid().to_string() {
        return Err(ApiError::refused(
            StatusCode::CONFLICT,
            "account-mismatch",
            "the signed-in account changed; no account was closed",
        ));
    }

    let close = CloseAccount::new(app.workbench.clone()).run(&account).await?;
    let close = close.ok_or(ApiError::unauthorized(NOBODY))?;

    let mut response = Json(ClosingOut::from(close)).into_response();
    app.cookies.clear_session(response.headers_mut());
    Ok(response)
}

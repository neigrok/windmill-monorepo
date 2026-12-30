use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::http::header::CACHE_CONTROL;
use axum::response::{IntoResponse, Response};
use domain::ledger::{ClaimRefusal, SignedTransaction};

use crate::app::App;
use crate::caller::{Client, Visitor};
use crate::errors::ApiError;
use crate::schemas::{ClaimIn, Fields, SubscriptionOut};

// A phone finishes its purchase on 200, 202 and 409, and claims it again after any other answer.
pub async fn claim_purchase(
    State(app): State<Arc<App>>,
    Client(client): Client,
    visitor: Visitor,
    Fields(sent): Fields<ClaimIn>,
) -> Result<Response, ApiError> {
    if !app.limits.admits_claim(client) {
        return Err(ApiError::rate_limited("rate limited"));
    }
    let account = visitor.signed_in("sign in first")?.account();
    let transaction = sent.signed_transaction.as_deref().and_then(SignedTransaction::parse);
    let transaction = transaction.ok_or(ApiError::from(ClaimRefusal::Invalid))?;
    let windmill_one = app.windmill_one.as_ref();
    let windmill_one = windmill_one.ok_or(ApiError::from(ClaimRefusal::Away("not followed")))?;

    let claimed = windmill_one.claim(account, &transaction, Arc::clone(&app.owners)).await?;
    let status = if claimed.is_shown {
        StatusCode::OK
    } else {
        StatusCode::ACCEPTED
    };
    let shown = SubscriptionOut::new(&claimed.standing, &app.paid_line, !claimed.is_shown)?;

    Ok((status, [(CACHE_CONTROL, "no-store")], Json(shown)).into_response())
}

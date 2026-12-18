use std::sync::Arc;
use std::time::Instant;

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use sync_core::id::AccountId;

use crate::errors::InternalError;
use crate::internal::accounts::Accounts;
use crate::internal::routes::{InternalDoor, InternalDoors};
use crate::internal::signup_forks::SignupForks;

// The name the platform sends on sign-up and on each rename; a field it adds first is ignored.
#[derive(Deserialize)]
pub struct AccountIn {
    name: String,
}

// `PUT /internal/accounts/{id}`: the account's name upserted (sync-server.md §9.4), `204` the same name again too.
pub async fn put_account<A: Accounts, F: SignupForks>(
    State(doors): State<Arc<InternalDoors<A, F>>>,
    Path(id): Path<String>,
    body: Bytes,
) -> Response {
    let began = Instant::now();

    let answered: Result<Response, InternalError> = async {
        let account = AccountId::new(&id).map_err(InternalError::AccountId)?;
        let named: AccountIn = serde_json::from_slice(&body).map_err(InternalError::Body)?;

        doors.accounts().put(&account, &named.name).await?;
        Ok(StatusCode::NO_CONTENT.into_response())
    }
    .await;

    InternalDoor::PutAccount.answer(began, answered)
}

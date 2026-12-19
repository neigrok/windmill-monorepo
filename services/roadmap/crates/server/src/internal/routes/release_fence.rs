use std::sync::Arc;
use std::time::Instant;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use sync_core::id::AccountId;

use crate::errors::InternalError;
use crate::internal::accounts::Accounts;
use crate::internal::routes::{InternalDoor, InternalDoors};
use crate::internal::signup_forks::SignupForks;

// `DELETE /internal/accounts/{id}/fence`: `204` once the account's writes open again, also if no fence stood.
pub async fn release_fence<A: Accounts, F: SignupForks>(
    State(doors): State<Arc<InternalDoors<A, F>>>,
    Path(id): Path<String>,
) -> Response {
    let began = Instant::now();

    let answered: Result<Response, InternalError> = async {
        let account = AccountId::new(&id).map_err(InternalError::AccountId)?;

        doors.accounts().release_fence(&account).await?;
        Ok(StatusCode::NO_CONTENT.into_response())
    }
    .await;

    InternalDoor::ReleaseFence.answer(began, answered)
}

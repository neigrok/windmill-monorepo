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

// `DELETE /internal/accounts/{id}` (sync-server.md §9.4): `204` once the account is gone, also if it was already.
pub async fn erase_account<A: Accounts, F: SignupForks>(
    State(doors): State<Arc<InternalDoors<A, F>>>,
    Path(id): Path<String>,
) -> Response {
    let began = Instant::now();

    let answered: Result<Response, InternalError> = async {
        let account = AccountId::new(&id).map_err(InternalError::AccountId)?;

        doors.accounts().erase(&account).await?;
        Ok(StatusCode::NO_CONTENT.into_response())
    }
    .await;

    InternalDoor::EraseAccount.answer(began, answered)
}

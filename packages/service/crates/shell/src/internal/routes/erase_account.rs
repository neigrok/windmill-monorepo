use std::sync::Arc;
use std::time::Instant;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use sync_core::id::AccountId;

use crate::engine::accounts::Accounts;
use crate::errors::InternalError;
use crate::internal::routes::AccountDoors;

// `DELETE /internal/accounts/{id}`: `204` once the account is gone, also if it was already.
pub async fn erase_account<A: Accounts>(
    State(doors): State<Arc<AccountDoors<A>>>,
    Path(id): Path<String>,
) -> Response {
    let began = Instant::now();

    let answered: Result<Response, InternalError> = async {
        let account = AccountId::new(&id).map_err(InternalError::AccountId)?;

        doors.accounts().erase(&account).await?;
        Ok(StatusCode::NO_CONTENT.into_response())
    }
    .await;

    doors.door("erase_account").answer(began, answered)
}

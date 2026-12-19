use std::sync::Arc;
use std::time::Instant;

use axum::Json;
use axum::extract::{Path, State};
use axum::response::{IntoResponse, Response};
use sync_core::id::AccountId;

use crate::errors::InternalError;
use crate::internal::accounts::Accounts;
use crate::internal::routes::account_footprint::FootprintOut;
use crate::internal::routes::{InternalDoor, InternalDoors};
use crate::internal::signup_forks::SignupForks;

// `POST /internal/accounts/{id}/fence`: the footprint as the `GET` answers it, the account fenced where it holds nothing.
pub async fn fence_account<A: Accounts, F: SignupForks>(
    State(doors): State<Arc<InternalDoors<A, F>>>,
    Path(id): Path<String>,
) -> Response {
    let began = Instant::now();

    let answered: Result<Response, InternalError> = async {
        let account = AccountId::new(&id).map_err(InternalError::AccountId)?;

        let footprint = doors.accounts().fence(&account).await?;
        Ok(Json(FootprintOut::new(footprint.holds())).into_response())
    }
    .await;

    InternalDoor::FenceAccount.answer(began, answered)
}

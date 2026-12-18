use std::sync::Arc;
use std::time::Instant;

use axum::Json;
use axum::extract::{Path, State};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use sync_core::id::AccountId;

use crate::errors::InternalError;
use crate::internal::accounts::Accounts;
use crate::internal::routes::{InternalDoor, InternalDoors};
use crate::internal::signup_forks::SignupForks;

// Whether the account holds roadmap data, for the platform's `AccountFootprint::anyData`.
#[derive(Serialize)]
pub struct FootprintOut {
    holds: bool,
}

impl FootprintOut {
    pub fn new(holds: bool) -> Self {
        Self { holds }
    }
}

// `GET /internal/accounts/{id}/footprint`: `{"holds": true}` while the engine holds anything of the account.
pub async fn account_footprint<A: Accounts, F: SignupForks>(
    State(doors): State<Arc<InternalDoors<A, F>>>,
    Path(id): Path<String>,
) -> Response {
    let began = Instant::now();

    let answered: Result<Response, InternalError> = async {
        let account = AccountId::new(&id).map_err(InternalError::AccountId)?;

        let holds = doors.accounts().holds_data(&account).await?;
        Ok(Json(FootprintOut::new(holds)).into_response())
    }
    .await;

    InternalDoor::AccountFootprint.answer(began, answered)
}

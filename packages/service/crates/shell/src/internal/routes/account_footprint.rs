use std::sync::Arc;
use std::time::Instant;

use axum::Json;
use axum::extract::{Path, State};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use sync_core::id::AccountId;
use sync_server::ports::store::Footprint;

use crate::engine::accounts::Accounts;
use crate::errors::InternalError;
use crate::internal::routes::AccountDoors;

// Whether the account holds any of the product's data, for the platform's `AccountFootprint::anyData`.
#[derive(Serialize)]
pub struct FootprintOut {
    holds: bool,
}

impl From<Footprint> for FootprintOut {
    fn from(footprint: Footprint) -> Self {
        Self {
            holds: footprint.holds(),
        }
    }
}

// `GET /internal/accounts/{id}/footprint`: `{"holds": true}` while the engine holds anything of the account.
pub async fn account_footprint<A: Accounts>(
    State(doors): State<Arc<AccountDoors<A>>>,
    Path(id): Path<String>,
) -> Response {
    let began = Instant::now();

    let answered: Result<Response, InternalError> = async {
        let account = AccountId::new(&id).map_err(InternalError::AccountId)?;

        let footprint = doors.accounts().footprint(&account).await?;
        Ok(Json(FootprintOut::from(footprint)).into_response())
    }
    .await;

    doors.door("account_footprint").answer(began, answered)
}

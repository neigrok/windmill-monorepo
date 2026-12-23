use std::sync::Arc;
use std::time::Instant;

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use sync_core::id::AccountId;
use sync_core::seq::FenceOrder;

use crate::errors::InternalError;
use crate::internal::accounts::Accounts;
use crate::internal::routes::account_footprint::FootprintOut;
use crate::internal::routes::{InternalDoor, InternalDoors};
use crate::internal::signup_forks::SignupForks;

// The order the platform drew for a link, which its fence and its release both carry; a field it adds first is ignored.
#[derive(Deserialize)]
pub struct FenceIn {
    order: u64,
}

impl FenceIn {
    // The order a body names, refused where no link draws it.
    pub fn read(body: &[u8]) -> Result<FenceOrder, InternalError> {
        let fence: FenceIn = serde_json::from_slice(body).map_err(InternalError::Body)?;
        FenceOrder::new(fence.order).ok_or(InternalError::FenceOrder(fence.order))
    }
}

// `POST /internal/accounts/{id}/fence`: the footprint, fenced at the link's order if empty; `409` behind a later order.
pub async fn fence_account<A: Accounts, F: SignupForks>(
    State(doors): State<Arc<InternalDoors<A, F>>>,
    Path(id): Path<String>,
    body: Bytes,
) -> Response {
    let began = Instant::now();

    let answered: Result<Response, InternalError> = async {
        let account = AccountId::new(&id).map_err(InternalError::AccountId)?;
        let order = FenceIn::read(&body)?;

        let footprint = doors.accounts().fence(&account, order).await?;
        Ok(Json(FootprintOut::from(footprint)).into_response())
    }
    .await;

    InternalDoor::FenceAccount.answer(began, answered)
}

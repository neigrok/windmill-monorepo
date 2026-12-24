use std::sync::Arc;
use std::time::Instant;

use axum::body::Bytes;
use axum::extract::rejection::BytesRejection;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use sync_core::id::AccountId;
use sync_core::seq::NameOrder;
use sync_server::actions::put_account::Named;

use crate::engine::accounts::Accounts;
use crate::errors::InternalError;
use crate::internal::routes::AccountDoors;

// The name the platform sends on sign-up and on each rename, with the order it sent it in; a field it adds first is ignored.
#[derive(Deserialize)]
pub struct AccountIn {
    name: String,
    order: u64,
}

// `PUT /internal/accounts/{id}`: the account's name upserted unless a later one is kept, `204` either way.
pub async fn put_account<A: Accounts>(
    State(doors): State<Arc<AccountDoors<A>>>,
    Path(id): Path<String>,
    body: Result<Bytes, BytesRejection>,
) -> Response {
    let began = Instant::now();

    let answered: Result<Response, InternalError> = async {
        let account = AccountId::new(&id).map_err(InternalError::AccountId)?;
        let named: AccountIn = serde_json::from_slice(&body?).map_err(InternalError::Body)?;
        let order = NameOrder::new(named.order).filter(|order| *order > NameOrder::ZERO);
        let order = order.ok_or(InternalError::NameOrder(named.order))?;

        let put = doors.accounts().put(&account, &named.name, order).await?;
        match put {
            Named::Kept => {}
            Named::Superseded { kept } => tracing::warn!(
                operation = doors.door("put_account").operation(),
                sent = order.get(),
                kept = kept.get(),
                "a name the platform sent before the one kept is dropped"
            ),
        }
        Ok(StatusCode::NO_CONTENT.into_response())
    }
    .await;

    doors.door("put_account").answer(began, answered)
}

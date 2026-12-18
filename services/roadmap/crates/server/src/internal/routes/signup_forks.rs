use std::sync::Arc;
use std::time::Instant;

use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use domain::ids::{AccountId as DomainAccount, TreeId};
use domain::plans::fork::Forked;
use serde::{Deserialize, Serialize};
use sync_core::id::AccountId;

use crate::errors::InternalError;
use crate::internal::accounts::Accounts;
use crate::internal::routes::{InternalDoor, InternalDoors};
use crate::internal::signup_forks::SignupForks;

// The fork a new account signed up by: its source, and the account as resolution names it.
#[derive(Deserialize)]
pub struct SignupForkIn {
    source: String,
    account: String,
}

// The root's copy the account now holds.
#[derive(Serialize)]
pub struct SignupForkOut {
    tree: String,
}

impl From<Forked> for SignupForkOut {
    fn from(forked: Forked) -> Self {
        Self {
            tree: forked.tree().text(),
        }
    }
}

// `POST /internal/signup-forks`: the fork planted in the new account, the same plant again answering the same copy.
pub async fn plant_signup_fork<A: Accounts, F: SignupForks>(
    State(doors): State<Arc<InternalDoors<A, F>>>,
    body: Bytes,
) -> Response {
    let began = Instant::now();

    let answered: Result<Response, InternalError> = async {
        let asked: SignupForkIn = serde_json::from_slice(&body).map_err(InternalError::Body)?;
        let source = TreeId::new(&asked.source).map_err(InternalError::Source)?;
        let account = AccountId::new(&asked.account).map_err(InternalError::AccountId)?;

        let forked = doors.forks().plant(&DomainAccount::new(account.as_str()), source).await?;
        Ok(Json(SignupForkOut::from(forked)).into_response())
    }
    .await;

    InternalDoor::PlantSignupFork.answer(began, answered)
}

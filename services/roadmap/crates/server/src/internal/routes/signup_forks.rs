use std::sync::Arc;
use std::time::Instant;

use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use axum::extract::rejection::BytesRejection;
use axum::response::{IntoResponse, Response};
use product_roadmap::ids::{AccountId as DomainAccount, TreeId};
use product_roadmap::plans::fork::Forked;
use serde::{Deserialize, Serialize};
use service_shell::errors::InternalError;
use service_shell::internal::doors::InternalDoor;
use sync_core::id::AccountId;

use crate::errors::SignupError;
use crate::internal::signup_forks::SignupForks;
use crate::product::ROADMAP;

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
pub async fn plant_signup_fork<F: SignupForks>(
    State(forks): State<Arc<F>>,
    body: Result<Bytes, BytesRejection>,
) -> Response {
    let began = Instant::now();

    let answered: Result<Response, SignupError> = async {
        let asked: SignupForkIn = serde_json::from_slice(&body.map_err(InternalError::from)?)
            .map_err(InternalError::Body)?;
        let source = TreeId::new(&asked.source).map_err(SignupError::Source)?;
        let account = AccountId::new(&asked.account).map_err(InternalError::AccountId)?;

        let forked = forks.plant(&DomainAccount::new(account.as_str()), source).await?;
        Ok(Json(SignupForkOut::from(forked)).into_response())
    }
    .await;

    InternalDoor::new(ROADMAP, "plant_signup_fork").answer(began, answered)
}

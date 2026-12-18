use std::sync::Arc;
use std::time::Instant;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};

use crate::credentials::credential::CredentialId;
use crate::internal::accounts::Accounts;
use crate::internal::routes::{InternalDoor, InternalDoors};
use crate::internal::signup_forks::SignupForks;

// `POST /internal/credentials/{id}/revoke`: `204` once the credential is revoked here, also where its id names nothing.
pub async fn revoke_credential<A: Accounts, F: SignupForks>(
    State(doors): State<Arc<InternalDoors<A, F>>>,
    Path(id): Path<String>,
) -> Response {
    let began = Instant::now();
    let credential = CredentialId::new(&id);

    doors.revocation().revoke(&credential);

    InternalDoor::RevokeCredential.answer(began, Ok(StatusCode::NO_CONTENT.into_response()))
}

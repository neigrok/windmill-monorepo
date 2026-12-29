use std::sync::Arc;
use std::time::Instant;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use service_web::failure::Failure;

use crate::credentials::credential::CredentialId;
use crate::engine::accounts::Accounts;
use crate::internal::routes::AccountDoors;

// `POST /internal/credentials/{id}/revoke`: `204` once the credential is revoked here, also where its id names nothing.
pub async fn revoke_credential<A: Accounts>(
    State(doors): State<Arc<AccountDoors<A>>>,
    Path(id): Path<String>,
) -> Response {
    let began = Instant::now();
    let credential = CredentialId::new(&id);

    doors.revocation().revoke(&credential);
    let answered: Result<Response, Failure> = Ok(StatusCode::NO_CONTENT.into_response());

    doors.door("revoke_credential").answer(began, answered)
}

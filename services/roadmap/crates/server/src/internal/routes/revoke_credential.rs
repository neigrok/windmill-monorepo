use std::sync::Arc;
use std::time::Instant;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use sync_server::ports::principal::SessionId;

use crate::credentials::credential::CredentialId;
use crate::internal::accounts::Accounts;
use crate::internal::routes::{InternalDoor, InternalDoors};

// `POST /internal/credentials/{id}/revoke` (roadmap-service.md §8.2): answered once no cached answer names the
// credential and no socket of a session by that id is open, `204` also where the id names nothing here.
pub async fn revoke_credential<A: Accounts>(
    State(doors): State<Arc<InternalDoors<A>>>,
    Path(id): Path<String>,
) -> Response {
    let began = Instant::now();
    let credential = CredentialId::new(&id);

    doors.credentials().revoke(&credential);
    doors.hub().revoke(&SessionId::new(credential.as_str()));

    InternalDoor::RevokeCredential.answer(began, Ok(StatusCode::NO_CONTENT.into_response()))
}

use actions::action::Action;
use actions::record_replica::{PushedReplica, RecordReplica};
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use domain::owed::ProductService;
use domain::session::{ReplicaId, SessionId};
use uuid::Uuid;

use crate::internal::askers::Asker;
use crate::internal::errors::InternalError;
use crate::internal::routes::InternalApp;
use crate::internal::schemas::ReplicaIn;

// A service writes of its own product alone.
pub async fn record_replica(
    State(app): State<InternalApp>,
    Asker(asker): Asker,
    Path((session, product)): Path<(String, String)>,
    body: Bytes,
) -> Result<StatusCode, InternalError> {
    let service = ProductService::parse(&product).ok_or(InternalError::NoDoor)?;
    if service != asker {
        return Err(InternalError::AnothersDoor(asker));
    }

    let expected = InternalError::Malformed("a replica, rp_ and 32 lowercase hexadecimal digits");
    let sent: Option<ReplicaIn> = serde_json::from_slice(&body).ok();
    let replica = sent.and_then(|sent| ReplicaId::parse(&sent.replica)).ok_or(expected)?;
    let session = Uuid::try_parse(&session).map_err(|_| InternalError::SessionEnded)?;

    let pushed = PushedReplica {
        session: SessionId::new(session),
        service,
        replica,
    };
    if !RecordReplica::new(app.workbench).run(&pushed).await? {
        return Err(InternalError::SessionEnded);
    }
    Ok(StatusCode::NO_CONTENT)
}

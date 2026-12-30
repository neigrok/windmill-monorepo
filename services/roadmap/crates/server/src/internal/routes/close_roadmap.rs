use std::sync::Arc;
use std::time::Instant;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use domain::ids::TreeId;
use service_shell::internal::doors::InternalDoor;

use crate::errors::{ApiError, SentError};
use crate::internal::closed_roadmaps::ClosedRoadmaps;
use crate::product::ROADMAP;

// `PUT /internal/closed-roadmaps/{tree}`: closes the roadmap whole, from its root; closed again it changes nothing.
pub async fn close_roadmap<C: ClosedRoadmaps>(
    State(closed_roadmaps): State<Arc<C>>,
    Path(tree): Path<String>,
) -> Response {
    let began = Instant::now();

    let answered: Result<Response, ApiError> = async {
        let tree = TreeId::new(&tree).map_err(|_| SentError::Tree(tree))?;

        closed_roadmaps.close(tree).await?;
        Ok(StatusCode::NO_CONTENT.into_response())
    }
    .await;

    InternalDoor::new(ROADMAP, "close_roadmap").answer(began, answered)
}

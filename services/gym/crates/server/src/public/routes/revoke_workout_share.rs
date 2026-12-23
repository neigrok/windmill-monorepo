use std::sync::Arc;
use std::time::Instant;

use actions::revoke_share::RevokeShareAction;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use domain::ids::WorkoutId;

use crate::errors::{ApiError, SentError};
use crate::public::routes::{AppRoute, AppRoutes};

// `DELETE /gym/v1/sessions/{id}/share`: the workout's link opens nothing from here on.
pub async fn revoke_workout_share(
    State(routes): State<Arc<AppRoutes>>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Response {
    let began = Instant::now();

    let answered: Result<Response, ApiError> = async {
        let owner = routes.owner(&headers).await?;
        let workout = WorkoutId::new(&id).map_err(SentError::Id)?;

        routes.write(&owner, RevokeShareAction::new(workout)).await?;

        Ok(StatusCode::NO_CONTENT.into_response())
    }
    .await;

    AppRoute::RevokeWorkoutShare.answer(began, answered)
}

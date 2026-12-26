use std::sync::Arc;
use std::time::Instant;

use actions::share_workout::ShareWorkoutAction;
use axum::Json;
use axum::extract::rejection::PathRejection;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use product_gym::ids::WorkoutId;
use rest::workout_share::WorkoutShareOut;

use crate::errors::{ApiError, SentError};
use crate::public::routes::{AppRoute, AppRoutes};

// `POST /gym/v1/sessions/{id}/share`: the link the workout is read by, the same one for as long as it opens.
pub async fn share_workout(
    State(routes): State<Arc<AppRoutes>>,
    path: Result<Path<String>, PathRejection>,
    headers: HeaderMap,
) -> Response {
    let began = Instant::now();

    let answered: Result<Response, ApiError> = async {
        let owner = routes.owner(&headers).await?;
        let Path(id) = path.map_err(SentError::Path)?;
        let workout = WorkoutId::new(&id).map_err(SentError::Id)?;

        let share = routes.write(&owner, ShareWorkoutAction::new(workout)).await?;

        Ok(Json(WorkoutShareOut::new(&share, routes.origin())).into_response())
    }
    .await;

    AppRoute::ShareWorkout.answer(began, answered)
}

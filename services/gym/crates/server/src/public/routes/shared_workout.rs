use std::sync::Arc;
use std::time::Instant;

use axum::Json;
use axum::extract::{Path, State};
use axum::response::{IntoResponse, Response};
use domain::share::ShareToken;
use rest::shared_workout::SharedWorkoutOut;

use crate::errors::ApiError;
use crate::public::routes::{AppRoute, AppRoutes};

// `GET /gym/v1/shared/{token}`: the workout, to whoever has its link.
pub async fn shared_workout(
    State(routes): State<Arc<AppRoutes>>,
    Path(token): Path<String>,
) -> Response {
    let began = Instant::now();

    let answered: Result<Response, ApiError> = async {
        let token = ShareToken::sent(&token).ok_or_else(ApiError::no_such_link)?;

        let shared = routes.read_shared_workout().run(&token).await?;
        let shared = shared.ok_or_else(ApiError::no_such_link)?;

        Ok((AppRoute::BY_LINK, Json(SharedWorkoutOut::from(&shared))).into_response())
    }
    .await;

    AppRoute::SharedWorkout.answer(began, answered)
}

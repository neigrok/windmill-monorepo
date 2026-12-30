use std::sync::Arc;
use std::time::Instant;

use axum::Extension;
use axum::extract::rejection::PathRejection;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::Response;
use product_gym::share::ShareToken;
use rest::shared_workout::SharedWorkoutOut;
use sync_http::head::Peer;

use crate::errors::ApiError;
use crate::public::routes::{AppRoute, AppRoutes};

// `GET /gym/v1/shared/{token}`: the workout, to whoever has its link.
pub async fn shared_workout(
    State(routes): State<Arc<AppRoutes>>,
    Extension(peer): Extension<Peer>,
    path: Result<Path<String>, PathRejection>,
    headers: HeaderMap,
) -> Response {
    let began = Instant::now();

    let answered: Result<Response, ApiError> = async {
        let Path(token) = path.map_err(|_| ApiError::no_such_link())?;
        let token = ShareToken::sent(&token).ok_or_else(ApiError::no_such_link)?;

        let reads = routes.shared_reads();
        let (turn, shared) = reads.read_workout(peer, &headers, token).await?;

        turn.answer(&SharedWorkoutOut::from(&shared))
    }
    .await;

    AppRoute::SharedWorkout.answer(began, answered)
}

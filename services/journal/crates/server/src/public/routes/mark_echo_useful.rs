use std::sync::Arc;
use std::time::Instant;

use axum::extract::rejection::PathRejection;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use echoes::signals::Reaction;
use product_journal::day::Day;

use crate::errors::ApiError;
use crate::public::routes::{EchoRoute, EchoRoutes};

// `POST /journal/v1/echoes/{day}/{match_day}/useful`: the page's echoes of that older day called useful, `204` also when there is none.
pub async fn mark_echo_useful(
    State(routes): State<Arc<EchoRoutes>>,
    path: Result<Path<(String, String)>, PathRejection>,
    headers: HeaderMap,
) -> Response {
    let began = Instant::now();

    let answered: Result<Response, ApiError> = async {
        let reader = routes.signed_in(&headers, "sign in to mark an echo useful").await?;
        let Path((day, match_day)) = path.map_err(|_| ApiError::BadDate)?;
        let day = Day::new(&day)?;
        let match_day = Day::new(&match_day)?;

        let reaction = Reaction::Useful;
        routes.signal().run(reader.account(), day, Some(match_day), reaction).await?;

        Ok(StatusCode::NO_CONTENT.into_response())
    }
    .await;

    EchoRoute::MarkEchoUseful.answer(began, answered)
}

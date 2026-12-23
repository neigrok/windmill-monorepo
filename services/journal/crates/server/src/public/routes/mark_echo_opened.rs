use std::sync::Arc;
use std::time::Instant;

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use echoes::signals::Reaction;
use pages::day::Day;

use crate::errors::ApiError;
use crate::public::routes::{EchoRoute, EchoRoutes};

// `POST /journal/v1/echoes/{day}/{match_day}/opened`: the reader walked back to that older day from the page, `204` also when there is none.
pub async fn mark_echo_opened(
    State(routes): State<Arc<EchoRoutes>>,
    Path((day, match_day)): Path<(String, String)>,
    headers: HeaderMap,
) -> Response {
    let began = Instant::now();

    let answered: Result<Response, ApiError> = async {
        let reader = routes.signed_in(&headers, "sign in").await?;
        let day = Day::new(&day)?;
        let match_day = Day::new(&match_day)?;

        let reaction = Reaction::Opened;
        routes.signal().run(reader.account(), day, Some(match_day), reaction).await?;

        Ok(StatusCode::NO_CONTENT.into_response())
    }
    .await;

    EchoRoute::MarkEchoOpened.answer(began, answered)
}

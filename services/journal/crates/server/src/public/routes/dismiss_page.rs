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

// `POST /journal/v1/echoes/{day}/dismiss`: every echo of the page waved away, `204` also when there is none.
pub async fn dismiss_page(
    State(routes): State<Arc<EchoRoutes>>,
    path: Result<Path<String>, PathRejection>,
    headers: HeaderMap,
) -> Response {
    let began = Instant::now();

    let answered: Result<Response, ApiError> = async {
        let reader = routes.signed_in(&headers, "sign in to dismiss an echo").await?;
        let Path(day) = path.map_err(|_| ApiError::BadDate)?;
        let day = Day::new(&day)?;

        routes.signal().run(reader.account(), day, None, Reaction::NotUseful).await?;

        Ok(StatusCode::NO_CONTENT.into_response())
    }
    .await;

    EchoRoute::DismissPage.answer(began, answered)
}

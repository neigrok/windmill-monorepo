use std::sync::Arc;
use std::time::Instant;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::http::header::{CACHE_CONTROL, LOCATION};
use axum::response::{IntoResponse, Response};
use domain::ids::TreeId;

use crate::errors::{ApiError, SentError};
use crate::public::pages::routes::{Page, PageRoutes};

// `GET /og/{id}.png`: every roadmap is shared with the site's card, so a roadmap's card sends there and reads nothing.
pub async fn og_card(State(pages): State<Arc<PageRoutes>>, Path(card): Path<String>) -> Response {
    let began = Instant::now();

    let Some(_tree) = card.strip_suffix(".png").and_then(|id| TreeId::new(id).ok()) else {
        let refused = ApiError::from(SentError::Card(card));
        return Page::OgCard.answer(began, Err(refused));
    };

    let headers = [
        (LOCATION, pages.origin().card_url()),
        (CACHE_CONTROL, Page::CACHED.to_owned()),
    ];
    let sent = (StatusCode::FOUND, headers).into_response();

    Page::OgCard.answer(began, Ok(sent))
}

use std::sync::Arc;
use std::time::Instant;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::http::header::{CACHE_CONTROL, LOCATION};
use axum::response::{IntoResponse, Response};
use product_roadmap::ids::TreeId;

use crate::errors::{ApiError, SentError};
use crate::public::pages::routes::{Page, PageRoutes};
use crate::public::pages::shell::WebRoot;

// `GET /og/{id}.png`: every roadmap is shared with the site's card, so a roadmap's card sends there and reads nothing.
pub async fn og_card(State(pages): State<Arc<PageRoutes>>, Path(card): Path<String>) -> Response {
    let began = Instant::now();

    let names_a_tree = card.strip_suffix(".png").is_some_and(|id| TreeId::new(id).is_ok());
    if !names_a_tree {
        let refused = ApiError::from(SentError::Card(card));
        return Page::OgCard.answer(began, Err(refused));
    }

    let headers = [
        (LOCATION, WebRoot::card_url(pages.origin())),
        (CACHE_CONTROL, Page::CACHED.to_owned()),
    ];
    let sent = (StatusCode::FOUND, headers).into_response();

    Page::OgCard.answer(began, Ok(sent))
}

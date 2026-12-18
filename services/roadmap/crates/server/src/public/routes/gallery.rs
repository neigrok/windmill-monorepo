use std::sync::Arc;
use std::time::Instant;

use actions::calls::ServerCalls;
use axum::Json;
use axum::extract::{RawQuery, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use domain::gallery::{Gallery, GalleryAsk, GalleryEntry};
use serde::Serialize;
use url::form_urlencoded;

use crate::errors::ApiError;
use crate::public::routes::{AppRoute, AppRoutes};

// The gallery's query: how many listings, after the one the cursor names; the last of a name repeated counts.
pub struct GalleryIn {
    limit: Option<String>,
    cursor: Option<String>,
}

impl GalleryIn {
    pub fn new(query: Option<&str>) -> GalleryIn {
        let mut asked = GalleryIn {
            limit: None,
            cursor: None,
        };
        for (name, value) in form_urlencoded::parse(query.unwrap_or_default().as_bytes()) {
            match name.as_ref() {
                "limit" => asked.limit = Some(value.into_owned()),
                "cursor" => asked.cursor = Some(value.into_owned()),
                _ => {}
            }
        }

        asked
    }
}

// One page of the public listings as the web's gallery reads it, the count of them all and the next page's cursor.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GalleryOut {
    entries: Vec<GalleryEntryOut>,
    count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    next_cursor: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GalleryEntryOut {
    id: String,
    title: String,
    total: usize,
    done: usize,
    updated_at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    dominant_kind: Option<&'static str>,
    forks: usize,
    mine: bool,
    forked: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    source_title: Option<String>,
}

impl From<Gallery> for GalleryOut {
    fn from(gallery: Gallery) -> Self {
        Self {
            entries: gallery.entries().into_iter().map(GalleryEntryOut::from).collect(),
            count: gallery.count(),
            next_cursor: gallery.next_cursor().map(|tree| tree.text()),
        }
    }
}

impl From<GalleryEntry<'_>> for GalleryEntryOut {
    fn from(entry: GalleryEntry<'_>) -> Self {
        let listing = entry.listing();
        let cover = listing.cover();

        Self {
            id: listing.tree().text(),
            title: cover.title().to_owned(),
            total: cover.counts().total(),
            done: cover.counts().done(),
            updated_at: listing.ranking().updated_at().millis(),
            dominant_kind: cover.dominant_kind().map(|hue| hue.name()),
            forks: listing.ranking().forks(),
            mine: entry.mine(),
            forked: entry.forked(),
            source_title: entry.source_title().map(str::to_owned),
        }
    }
}

// `GET /v1/gallery?limit&cursor`: one page of the public listings in rank order, and what the asker owns and forked.
pub async fn gallery<C: ServerCalls>(
    State(routes): State<Arc<AppRoutes<C>>>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> Response {
    let began = Instant::now();

    let answered: Result<Response, ApiError> = async {
        let sent = GalleryIn::new(query.as_deref());
        let asked = GalleryAsk::new(sent.limit.as_deref(), sent.cursor.as_deref())?;
        let reader = routes.admission().admit(&headers).await?;

        let gallery = routes.gallery().run(&reader, asked).await?;

        Ok(Json(GalleryOut::from(gallery)).into_response())
    }
    .await;

    AppRoute::Gallery.answer(began, answered)
}

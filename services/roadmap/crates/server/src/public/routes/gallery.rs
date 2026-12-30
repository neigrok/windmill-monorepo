use std::sync::Arc;
use std::time::Instant;

use actions::calls::ServerCalls;
use axum::Json;
use axum::extract::{RawQuery, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use product_roadmap::errors::AskError;
use product_roadmap::gallery::GalleryAsk;
use rest::gallery::GalleryOut;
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

    pub fn asked(&self) -> Result<GalleryAsk, AskError> {
        GalleryAsk::new(self.limit.as_deref(), self.cursor.as_deref())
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
        let asked = GalleryIn::new(query.as_deref()).asked()?;
        let reader = routes.reader(&headers).await?;

        let gallery = routes.gallery().run(&reader, asked).await?;

        Ok(Json(GalleryOut::from(gallery)).into_response())
    }
    .await;

    AppRoute::Gallery.answer(began, answered)
}

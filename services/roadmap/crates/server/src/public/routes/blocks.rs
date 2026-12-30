use std::sync::Arc;
use std::time::Instant;

use actions::calls::ServerCalls;
use axum::Json;
use axum::extract::{RawQuery, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use rest::blocks::BlocksOut;

use crate::errors::ApiError;
use crate::page::PageIn;
use crate::public::routes::{AppRoute, AppRoutes};

// `GET /v1/blocks?offset&limit`: a page of the caller's blocks, newest first, each by the roadmap it was pressed on.
pub async fn blocks<C: ServerCalls>(
    State(routes): State<Arc<AppRoutes<C>>>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> Response {
    let began = Instant::now();

    let answered: Result<Response, ApiError> = async {
        let asked = PageIn::new(query.as_deref()).asked("blocks")?;
        let account = routes.signed_in(&headers, "see your blocks").await?;

        let page = routes.blocks().list().run(&account, asked).await?;

        Ok(Json(BlocksOut::from(page)).into_response())
    }
    .await;

    AppRoute::Blocks.answer(began, answered)
}

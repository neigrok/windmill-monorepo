use std::sync::Arc;
use std::time::Instant;

use actions::calls::ServerCalls;
use axum::Json;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use domain::ids::TreeId;
use rest::blocks::TreeBlockOut;

use crate::errors::{ApiError, SentError};
use crate::public::routes::{AppRoute, AppRoutes};

// `GET /v1/trees/{id}/block`: whether the caller pressed block on this very roadmap; on another of its owner's is no.
pub async fn tree_block<C: ServerCalls>(
    State(routes): State<Arc<AppRoutes<C>>>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Response {
    let began = Instant::now();

    let answered: Result<Response, ApiError> = async {
        let account = routes.signed_in(&headers, "see your blocks").await?;
        let tree = TreeId::new(&id).map_err(|_| SentError::Tree(id.clone()))?;

        let blocks = routes.blocks().find().run(&account).await?;

        Ok(Json(TreeBlockOut::from(blocks.pressed_on(tree))).into_response())
    }
    .await;

    AppRoute::TreeBlock.answer(began, answered)
}

use std::sync::Arc;
use std::time::Instant;

use actions::calls::ServerCalls;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use domain::ids::TreeId;

use crate::errors::{ApiError, SentError};
use crate::public::routes::{AppRoute, AppRoutes};

// `DELETE /v1/trees/{id}/block`: the block pressed on this roadmap taken back, be it private or gone by now, or none.
pub async fn unblock_owner<C: ServerCalls>(
    State(routes): State<Arc<AppRoutes<C>>>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Response {
    let began = Instant::now();

    let answered: Result<Response, ApiError> = async {
        let account = routes.signed_in(&headers, "unblock").await?;
        let tree = TreeId::new(&id).map_err(|_| SentError::Tree(id.clone()))?;

        routes.blocks().unblock().run(&account, tree).await?;

        Ok(StatusCode::NO_CONTENT.into_response())
    }
    .await;

    AppRoute::UnblockOwner.answer(began, answered)
}

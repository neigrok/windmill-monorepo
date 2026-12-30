use std::sync::Arc;
use std::time::Instant;

use actions::calls::ServerCalls;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use domain::ids::TreeId;

use crate::errors::{ApiError, SentError};
use crate::public::routes::{AppRoute, AppRoutes};

// `PUT /v1/trees/{id}/block`: the roadmap's owner blocked for the signed-in caller, who is not told whose it is.
pub async fn block_owner<C: ServerCalls>(
    State(routes): State<Arc<AppRoutes<C>>>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Response {
    let began = Instant::now();

    let answered: Result<Response, ApiError> = async {
        let account = routes.signed_in(&headers, "block").await?;
        let tree = TreeId::new(&id).map_err(|_| SentError::Tree(id.clone()))?;

        routes.blocks().block().run(&account, tree).await?;

        Ok(StatusCode::NO_CONTENT.into_response())
    }
    .await;

    AppRoute::BlockOwner.answer(began, answered)
}

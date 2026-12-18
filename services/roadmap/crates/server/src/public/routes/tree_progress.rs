use std::sync::Arc;
use std::time::Instant;

use actions::calls::ServerCalls;
use axum::Json;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use domain::ids::TreeId;
use rest::tree_progress::ProgressOut;

use crate::errors::{ApiError, SentError};
use crate::public::routes::{AppRoute, AppRoutes};

// `GET /v1/trees/{id}/progress`: the owner's marks to the owner, what readers are shown to anyone else.
pub async fn tree_progress<C: ServerCalls>(
    State(routes): State<Arc<AppRoutes<C>>>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Response {
    let began = Instant::now();

    let answered: Result<Response, ApiError> = async {
        let reader = routes.admission().admit(&headers).await?;
        let tree = TreeId::new(&id).map_err(|_| SentError::Tree(id.clone()))?;

        let shown = routes.progress().run(&reader, tree).await?;

        Ok(Json(ProgressOut::from(shown)).into_response())
    }
    .await;

    AppRoute::TreeProgress.answer(began, answered)
}

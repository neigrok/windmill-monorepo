use std::sync::Arc;
use std::time::Instant;

use actions::revoke_log_share::RevokeLogShareAction;
use axum::extract::rejection::PathRejection;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use product_gym::ids::LogShareId;

use crate::errors::{ApiError, SentError};
use crate::public::routes::{AppRoute, AppRoutes};

// `DELETE /gym/v1/log-shares/{id}`: the link opens nothing from here on, and its id makes no other.
pub async fn revoke_log_share(
    State(routes): State<Arc<AppRoutes>>,
    path: Result<Path<String>, PathRejection>,
    headers: HeaderMap,
) -> Response {
    let began = Instant::now();

    let answered: Result<Response, ApiError> = async {
        let owner = routes.owner(&headers).await?;
        let Path(id) = path.map_err(SentError::Path)?;
        let share = LogShareId::new(&id).map_err(SentError::Id)?;

        routes.write(&owner, RevokeLogShareAction::new(share)).await?;

        Ok(StatusCode::NO_CONTENT.into_response())
    }
    .await;

    AppRoute::RevokeLogShare.answer(began, answered)
}

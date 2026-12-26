use std::sync::Arc;
use std::time::Instant;

use axum::Json;
use axum::extract::rejection::QueryRejection;
use axum::extract::{Query, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use product_gym::reads::history::PageLimit;
use rest::log_share::LogSharesOut;
use serde::Deserialize;

use crate::errors::{ApiError, SentError};
use crate::public::routes::{AppRoute, AppRoutes};

#[derive(Deserialize)]
pub struct LogSharesIn {
    limit: Option<usize>,
    offset: Option<u32>,
}

// `GET /gym/v1/log-shares?limit&offset`: the links that open the log now, newest first.
pub async fn list_log_shares(
    State(routes): State<Arc<AppRoutes>>,
    query: Result<Query<LogSharesIn>, QueryRejection>,
    headers: HeaderMap,
) -> Response {
    let began = Instant::now();

    let answered: Result<Response, ApiError> = async {
        let owner = routes.owner(&headers).await?;
        let Query(asked) = query.map_err(SentError::Query)?;
        let limit = match asked.limit {
            Some(limit) => PageLimit::new(limit).map_err(SentError::Bounds)?,
            None => PageLimit::DEFAULT,
        };

        let offset = asked.offset.unwrap_or_default();
        let shares = routes.list_log_shares().run(&owner, limit, offset).await?;

        Ok(Json(LogSharesOut::new(&shares, routes.origin())).into_response())
    }
    .await;

    AppRoute::ListLogShares.answer(began, answered)
}

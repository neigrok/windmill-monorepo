use std::sync::Arc;
use std::time::Instant;

use axum::Extension;
use axum::extract::rejection::{PathRejection, QueryRejection};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::response::Response;
use domain::ids::{MovementId, RoutineId, WorkoutId};
use domain::reads::history::{HistoryFilter, PageCursor, PageLimit};
use domain::share::ShareToken;
use domain::time::{EpochMillis, Period};
use rest::history::HistoryOut;
use serde::Deserialize;
use sync_http::head::Peer;

use crate::errors::{ApiError, SentError};
use crate::public::routes::{AppRoute, AppRoutes};
use crate::public::time_zone::ReaderZone;

// What of a log its reader asks for: a part of what the link opens, a page of it, and by whose calendar.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HistoryIn {
    from: Option<u64>,
    until: Option<u64>,
    exercise: Option<String>,
    routine: Option<String>,
    before: Option<u64>,
    before_id: Option<String>,
    limit: Option<usize>,
    time_zone: Option<String>,
    projection: Option<ProjectionIn>,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProjectionIn {
    Progress,
}

impl HistoryIn {
    pub fn filter(&self) -> Result<HistoryFilter, SentError> {
        let from = self.from.map_or(Period::WHOLE.from(), EpochMillis::new);
        let until = self.until.map_or(Period::WHOLE.until(), EpochMillis::new);

        let mut filter = HistoryFilter::new(Period::new(from, until)?);
        if let Some(movement) = &self.exercise {
            filter = filter.with_movement(MovementId::new(movement)?);
        }
        if let Some(routine) = &self.routine {
            filter = filter.with_routine(RoutineId::new(routine)?);
        }
        Ok(filter)
    }

    pub fn cursor(&self) -> Result<Option<PageCursor>, SentError> {
        let last = self.before_id.as_deref().map(WorkoutId::new).transpose()?;

        match (self.before, last) {
            (None, None) => Ok(None),
            (None, Some(_)) => Err(SentError::CursorAlone),
            (Some(before), last) => Ok(Some(PageCursor::new(EpochMillis::new(before), last)?)),
        }
    }

    pub fn limit(&self) -> Result<PageLimit, SentError> {
        match self.limit {
            Some(limit) => Ok(PageLimit::new(limit)?),
            None => Ok(PageLimit::DEFAULT),
        }
    }

    pub fn zone(&self) -> Result<ReaderZone, SentError> {
        match &self.time_zone {
            Some(name) => ReaderZone::new(name),
            None => Ok(ReaderZone::UTC),
        }
    }
}

// `GET /gym/v1/shared-logs/{token}`: the log, to whoever has its link, and never more of it than the link opens.
pub async fn shared_log(
    State(routes): State<Arc<AppRoutes>>,
    Extension(peer): Extension<Peer>,
    path: Result<Path<String>, PathRejection>,
    query: Result<Query<HistoryIn>, QueryRejection>,
    headers: HeaderMap,
) -> Response {
    let began = Instant::now();

    let answered: Result<Response, ApiError> = async {
        let Path(token) = path.map_err(|_| ApiError::no_such_link())?;
        let token = ShareToken::sent(&token).ok_or_else(ApiError::no_such_link)?;
        let Query(asked) = query.map_err(SentError::Query)?;
        let filter = asked.filter()?;
        let cursor = asked.cursor()?;
        let limit = asked.limit()?;
        let zone = asked.zone()?;

        let reads = routes.shared_reads();
        let (turn, shared) = reads.read_log(peer, &headers, token, filter).await?;

        let history = shared.history();
        let page = history.page(cursor.as_ref(), limit);
        let out = HistoryOut::new(history, &page, &zone).with_share(shared.share());
        let out = match asked.projection {
            Some(ProjectionIn::Progress) => out.with_progress(history, shared.read_at()),
            None => out,
        };

        turn.answer(&out)
    }
    .await;

    AppRoute::SharedLog.answer(began, answered)
}

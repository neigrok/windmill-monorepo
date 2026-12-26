use std::sync::Arc;
use std::time::Instant;

use axum::Extension;
use axum::extract::rejection::{PathRejection, QueryRejection};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::response::Response;
use product_gym::ids::{MovementId, RoutineId, WorkoutId};
use product_gym::reads::history::{HistoryFilter, PageCursor, PageLimit};
use product_gym::share::ShareToken;
use product_gym::time::{EpochMillis, Period};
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

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path as FilePath;

    use binding::binding::GymBinding;
    use binding::seeds::SeedList;
    use binding::stored_rows::StoredRows;
    use product_gym::reads::history::{History, HistoryWorkout};
    use product_gym::workout::LoggedWorkout;
    use serde_json::{Value, json};
    use sync_core::id::ScopeKey;
    use sync_core::jcs::Canonical;
    use sync_core::json::Json;
    use sync_core::row::Row;

    use super::*;

    #[test]
    fn a_link_shows_a_log_as_every_device_shows_its_own() {
        let corpus = FilePath::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../../packages/api-contract/gym/domain/training-reads.json");
        let cases: Vec<Value> = serde_json::from_str(&fs::read_to_string(corpus).unwrap()).unwrap();
        let binding = GymBinding::new().unwrap();
        let seeds = SeedList::new().unwrap().seeds().unwrap();
        let canonical =
            |value: &Value| Canonical::new(&Json::parse(value.to_string().as_bytes()).unwrap());

        let mut answered = Vec::new();
        let mut expected = Vec::new();
        for case in &cases {
            let input = &case["input"];
            let method = input["input"]["method"].as_str();
            let is_progress = input["read"] == "StatsProgress" || method == Some("progress");
            if !is_progress && method != Some("history") {
                continue;
            }

            let mut rows = StoredRows::new(
                Arc::clone(binding.declarations()),
                &ScopeKey::parse("acct:John Doe/gym").unwrap(),
            );
            for drawn in input["records"]["drawn"].as_array().unwrap() {
                let mut row = json!({"rc": 0, "ru": 0});
                row.as_object_mut().unwrap().extend(drawn.as_object().unwrap().clone());
                let row = Json::parse(row.to_string().as_bytes()).unwrap();
                rows.keep(&Row::decode(binding.registry(), &row).unwrap());
            }

            let asked = input["input"]["args"].get(0).cloned().unwrap_or_else(|| json!({}));
            let asked: HistoryIn = serde_json::from_value(asked).unwrap();
            let filter = asked.filter().unwrap();
            let cursor = asked.cursor().unwrap();
            let zone = asked.zone().unwrap();

            let movements = rows.movements(&seeds).unwrap();
            let workouts = LoggedWorkout::all(rows.records().unwrap(), rows.records().unwrap());
            let workouts = workouts.into_iter().map(|own| HistoryWorkout::new(own, &movements));
            let history = History::new(workouts.collect(), &filter);

            let page = history.page(cursor.as_ref(), asked.limit().unwrap());
            let now = EpochMillis::new(input["now"].as_u64().unwrap());
            let out = HistoryOut::new(&history, &page, &zone).with_progress(&history, now);
            let mut shown = json!(out);
            let progress = shown.as_object_mut().unwrap().remove("progress").unwrap();
            let shown = if is_progress { progress } else { shown };

            answered.push((&case["name"], canonical(&shown)));
            expected.push((&case["name"], canonical(&case["expect"]["result"])));
        }

        assert_eq!(answered.len(), 12);
        assert_eq!(answered, expected);
    }
}

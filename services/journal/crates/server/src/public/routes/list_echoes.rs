use std::sync::Arc;
use std::time::Instant;

use axum::extract::rejection::QueryRejection;
use axum::extract::{Query, State};
use axum::http::HeaderMap;
use axum::http::header::CONTENT_TYPE;
use axum::response::{IntoResponse, Response};
use echoes::standing::{EchoList, ListedEcho, ListedPage};
use product_journal::day::Day;
use serde::{Deserialize, Serialize};

use crate::errors::ApiError;
use crate::public::routes::{EchoRoute, EchoRoutes};

// The first and the last day asked about. One that is empty or unsent has no bound.
#[derive(Deserialize)]
pub struct DaysIn {
    #[serde(default)]
    from: String,
    #[serde(default)]
    to: String,
}

// The pages that have echoes, the newest first, and how many pages of the journal hold writing.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EchoListOut {
    pages: Vec<ListedPageOut>,
    pages_written: usize,
    floor_waived: bool,
}

impl EchoListOut {
    // The apps offer Echoes once enough pages are written, a floor that is waived for the owner.
    pub fn new(list: EchoList, is_floor_waived: bool) -> Self {
        Self {
            pages_written: list.written_count(),
            pages: list.into_pages().into_iter().map(ListedPageOut::from).collect(),
            floor_waived: is_floor_waived,
        }
    }
}

#[derive(Serialize)]
pub struct ListedPageOut {
    day: String,
    matches: Vec<ListedEchoOut>,
}

impl From<ListedPage> for ListedPageOut {
    fn from(page: ListedPage) -> Self {
        Self {
            day: page.day().text(),
            matches: page.into_echoes().into_iter().map(ListedEchoOut::from).collect(),
        }
    }
}

// An older page's words, and which of the places where it says them is meant.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListedEchoOut {
    day: String,
    text: String,
    is_self: bool,
    source: &'static str,
    useful: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    occurrence_hint: Option<usize>,
}

// Each echo is let go as it is told, so that a long list is not in memory twice.
impl From<ListedEcho> for ListedEchoOut {
    fn from(listed: ListedEcho) -> Self {
        let echo = listed.echo();

        Self {
            day: echo.match_day().text(),
            text: echo.quote().text().to_owned(),
            is_self: echo.worth().is_own_voice(),
            source: listed.source().name(),
            useful: echo.is_useful(),
            occurrence_hint: listed.occurrence(),
        }
    }
}

// `GET /journal/v1/echoes?from&to`: the echoes of the reader's own pages of those days.
pub async fn list_echoes(
    State(routes): State<Arc<EchoRoutes>>,
    headers: HeaderMap,
    days: Result<Query<DaysIn>, QueryRejection>,
) -> Response {
    let began = Instant::now();

    let answered: Result<Response, ApiError> = async {
        let reader = routes.signed_in(&headers, "sign in to read your echoes").await?;
        let Query(days) = days.map_err(|_| ApiError::BadDate)?;
        let first = match days.from.as_str() {
            "" => Day::FIRST,
            from => Day::new(from)?,
        };
        let last = match days.to.as_str() {
            "" => Day::LAST,
            to => Day::new(to)?,
        };

        let (turn, list) = routes.lists().read(&reader, first..=last).await?;
        let answer = turn.answer(&EchoListOut::new(list, reader.is_owner()))?;

        let headers = [(CONTENT_TYPE, "application/json")];
        Ok((headers, answer.into_body()).into_response())
    }
    .await;

    EchoRoute::ListEchoes.answer(began, answered)
}

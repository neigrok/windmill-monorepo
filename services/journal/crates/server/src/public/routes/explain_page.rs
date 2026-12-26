use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use actions::compare_page::ComparedPage;
use actions::explain_page::ExplainedPage;
use axum::Json;
use axum::extract::rejection::PathRejection;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use echoes::echo_page::{Derivation, EchoPage, Settlement};
use echoes::ids::PassageId;
use echoes::selection::{CandidateNote, TriggerTrace};
use echoes::standing::StandingEcho;
use product_journal::day::Day;
use serde::Serialize;

use crate::errors::ApiError;
use crate::public::routes::{EchoRoute, EchoRoutes};

// What is owed for a page, why each of its passages has the echoes it has, and the echoes themselves.
#[derive(Serialize)]
pub struct ExplanationOut {
    page: PageStateOut,
    triggers: Vec<TriggerOut>,
    echoes: Vec<StandingEchoOut>,
}

impl From<&ExplainedPage> for ExplanationOut {
    fn from(explained: &ExplainedPage) -> Self {
        let triggers = explained.compared().map(TriggerOut::list).unwrap_or_default();
        let echoes = explained.echoes().iter();

        Self {
            page: PageStateOut::from(explained.page()),
            triggers,
            echoes: echoes
                .map(|echo| StandingEchoOut::new(echo, explained.is_dismissed(echo)))
                .collect(),
        }
    }
}

// A page as Echoes keeps it. `dueAt` is when a page that is owed something may be taken.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PageStateOut {
    day: String,
    state: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    cause: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    due_at: Option<u64>,
    saved_at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    cut_by: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    embedded_by: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    judged_by: Option<String>,
    attempts: u32,
    unanswered: u32,
}

impl From<&EchoPage> for PageStateOut {
    fn from(page: &EchoPage) -> Self {
        let state = match page.derivation() {
            Derivation::Due { .. } => "due",
            Derivation::Claimed { .. } => "claimed",
            Derivation::Settled(Settlement::Derived) => "derived",
            Derivation::Settled(Settlement::Declined) => "declined",
            Derivation::Resting => "resting",
        };

        Self {
            day: page.day().text(),
            state,
            cause: page.cause().map(|cause| cause.name()),
            due_at: page.ready_at().map(|ready_at| ready_at.millis()),
            saved_at: page.content().saved_at().millis(),
            cut_by: page.cut().map(|cut| cut.segment().as_str().to_owned()),
            embedded_by: page.cut().map(|cut| cut.embed().as_str().to_owned()),
            judged_by: page.derived().map(|versions| versions.judge().as_str().to_owned()),
            attempts: page.attempts(),
            unanswered: page.unanswered().count(),
        }
    }
}

// One passage of the page: how many of the older ones say much the same, and what was thought of each that came near.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TriggerOut {
    text: String,
    crowd: usize,
    is_refrain: bool,
    retrieved: usize,
    mean: f64,
    deviation: f64,
    candidates: Vec<CandidateOut>,
}

impl TriggerOut {
    pub fn list(compared: &ComparedPage) -> Vec<Self> {
        let passages = compared.newest().iter().chain(compared.own());
        let texts: HashMap<PassageId, &str> =
            passages.map(|passage| (passage.id(), passage.text())).collect();

        let traces = compared.selection().traces().iter();
        traces.map(|trace| Self::new(trace, &texts)).collect()
    }

    pub fn new(trace: &TriggerTrace, texts: &HashMap<PassageId, &str>) -> Self {
        let text = |passage: PassageId| texts.get(&passage).copied().unwrap_or_default().to_owned();
        let candidates = trace.notes().iter();

        Self {
            text: text(trace.trigger()),
            crowd: trace.crowd(),
            is_refrain: trace.is_refrain(),
            retrieved: trace.retrieved(),
            mean: trace.mean(),
            deviation: trace.deviation(),
            candidates: candidates
                .map(|note| CandidateOut::new(note, text(note.passage())))
                .collect(),
        }
    }
}

// An older passage that was thought of, and what became of it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CandidateOut {
    day: String,
    text: String,
    fate: &'static str,
    cosine: f32,
    age_days: i64,
    z: f64,
    score: f64,
    family_size: usize,
}

impl CandidateOut {
    pub fn new(note: &CandidateNote, text: String) -> Self {
        Self {
            day: note.day().text(),
            text,
            fate: note.fate().name(),
            cosine: note.cosine(),
            age_days: note.age_days(),
            z: note.z(),
            score: note.score(),
            family_size: note.family_size(),
        }
    }
}

// An echo of the page as it is stored, those its reader waved away among them.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StandingEchoOut {
    trigger: String,
    day: String,
    text: String,
    cosine: f32,
    relation: f32,
    is_self: bool,
    curator: String,
    useful: bool,
    dismissed: bool,
}

impl StandingEchoOut {
    pub fn new(echo: &StandingEcho, is_dismissed: bool) -> Self {
        let worth = echo.worth();

        Self {
            trigger: echo.trigger().text().to_owned(),
            day: echo.match_day().text(),
            text: echo.quote().text().to_owned(),
            cosine: worth.cosine(),
            relation: worth.relation(),
            is_self: worth.is_own_voice(),
            curator: worth.curator().as_str().to_owned(),
            useful: echo.is_useful(),
            dismissed: is_dismissed,
        }
    }
}

// `GET /journal/v1/admin/echoes/explain/{day}`: why the owner's own page has the echoes it has, by what is stored now.
pub async fn explain_page(
    State(routes): State<Arc<EchoRoutes>>,
    path: Result<Path<String>, PathRejection>,
    headers: HeaderMap,
) -> Response {
    let began = Instant::now();

    let answered: Result<Response, ApiError> = async {
        let presented = headers.get("x-admin-token").and_then(|token| token.to_str().ok());
        if !routes.is_admin(presented) {
            return Err(ApiError::NoAdminToken);
        }
        let reader = routes.signed_in(&headers, "sign in as the owner of the page").await?;
        if !reader.is_owner() {
            return Err(ApiError::NotTheOwner);
        }
        let Path(day) = path.map_err(|_| ApiError::BadDate)?;
        let day = Day::new(&day)?;

        let explained = routes.explain().run(reader.account(), day).await?;

        let explained = explained.ok_or(ApiError::NoPage)?;
        Ok(Json(ExplanationOut::from(&explained)).into_response())
    }
    .await;

    EchoRoute::ExplainPage.answer(began, answered)
}

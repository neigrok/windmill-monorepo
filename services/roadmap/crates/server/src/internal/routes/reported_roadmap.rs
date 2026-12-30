use std::sync::Arc;
use std::time::Instant;

use axum::Json;
use axum::extract::{Path, RawQuery, State};
use axum::response::{IntoResponse, Response};
use domain::closed_roadmaps::{PublicCopy, ReportedRoadmap};
use domain::ids::TreeId;
use domain::records::Visibility;
use domain::time::EpochMillis;
use serde::Serialize;
use service_shell::internal::doors::InternalDoor;

use crate::errors::{ApiError, SentError};
use crate::internal::closed_roadmaps::ClosedRoadmaps;
use crate::page::PageIn;
use crate::product::ROADMAP;

// How a reported roadmap stands, by its root, and a page of its public copies, without a title; no owner, it is not there.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportedRoadmapOut {
    tree: String,
    owner: Option<String>,
    public: bool,
    closed_at: Option<u64>,
    copies: Vec<PublicCopyOut>,
    count: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicCopyOut {
    tree: String,
    owner: String,
    copied_at: Option<u64>,
}

impl From<ReportedRoadmap> for ReportedRoadmapOut {
    fn from(reported: ReportedRoadmap) -> Self {
        Self {
            tree: reported.root().text(),
            owner: reported.owner().map(|owner| owner.as_str().to_owned()),
            public: reported.reach() == Visibility::Public,
            closed_at: reported.closed_at().map(EpochMillis::millis),
            copies: reported.copies().iter().map(PublicCopyOut::from).collect(),
            count: reported.count(),
        }
    }
}

impl From<&PublicCopy> for PublicCopyOut {
    fn from(copy: &PublicCopy) -> Self {
        Self {
            tree: copy.tree().text(),
            owner: copy.owner().as_str().to_owned(),
            copied_at: copy.born_at().map(EpochMillis::millis),
        }
    }
}

// `GET /internal/closed-roadmaps/{tree}?offset&limit`: whether it is closed and public, and its public copies.
pub async fn reported_roadmap<C: ClosedRoadmaps>(
    State(closed_roadmaps): State<Arc<C>>,
    Path(tree): Path<String>,
    RawQuery(query): RawQuery,
) -> Response {
    let began = Instant::now();

    let answered: Result<Response, ApiError> = async {
        let tree = TreeId::new(&tree).map_err(|_| SentError::Tree(tree))?;
        let asked = PageIn::new(query.as_deref()).asked("copies")?;

        let reported = closed_roadmaps.read(tree, asked).await?;
        Ok(Json(ReportedRoadmapOut::from(reported)).into_response())
    }
    .await;

    InternalDoor::new(ROADMAP, "reported_roadmap").answer(began, answered)
}

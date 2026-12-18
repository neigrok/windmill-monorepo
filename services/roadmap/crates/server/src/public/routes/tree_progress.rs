use std::sync::Arc;
use std::time::Instant;

use actions::calls::ServerCalls;
use axum::Json;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use domain::ids::TreeId;
use domain::reads::progress::{ShownProgress, SubtreeCounts};
use domain::records::Mark;
use serde::Serialize;

use crate::errors::{ApiError, SentError};
use crate::public::routes::{AppRoute, AppRoutes};

// A roadmap's marks and its loaded subtrees' counts, as the web's ProgressLattice and the iPhone's sharing read them.
#[derive(Serialize)]
pub struct ProgressOut {
    marks: Vec<MarkOut>,
    subtrees: Vec<SubtreeOut>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MarkOut {
    node: String,
    status: &'static str,
    at: String,
    marked_at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    out_of_order: Option<bool>,
}

#[derive(Serialize)]
pub struct SubtreeOut {
    node: String,
    tree: String,
    done: usize,
    total: usize,
}

impl From<ShownProgress> for ProgressOut {
    fn from(shown: ShownProgress) -> Self {
        Self {
            marks: shown.marks().iter().map(MarkOut::from).collect(),
            subtrees: shown.subtrees().iter().map(SubtreeOut::from).collect(),
        }
    }
}

impl From<&Mark> for MarkOut {
    fn from(mark: &Mark) -> Self {
        Self {
            node: mark.step().as_str().to_owned(),
            status: mark.status().name(),
            at: mark.stamp().text(),
            marked_at: mark.recorded_at().map_or(0, |at| at.millis()),
            out_of_order: mark.out_of_order().then_some(true),
        }
    }
}

impl From<&SubtreeCounts> for SubtreeOut {
    fn from(subtree: &SubtreeCounts) -> Self {
        Self {
            node: subtree.step().as_str().to_owned(),
            tree: subtree.tree().text(),
            done: subtree.counts().done(),
            total: subtree.counts().total(),
        }
    }
}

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

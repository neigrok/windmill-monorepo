pub mod fork_tree;
pub mod gallery;
pub mod mcp;
pub mod protected_resource;
pub mod tree_activity;
pub mod tree_progress;

use std::sync::Arc;
use std::time::Instant;

use actions::calls::ServerCalls;
use actions::edit_tree::EditTree;
use actions::fork_tree::ForkTree;
use actions::read_activity::ReadActivity;
use actions::read_gallery::ReadGallery;
use actions::read_progress::ReadProgress;
use actions::reads::StoreReads;
use axum::extract::DefaultBodyLimit;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Serialize;
use storage::activity::PgActivity;
use storage::forks::PgForks;
use storage::listings::PgListings;
use sync_postgres::store::PgStore;

use crate::credentials::admission::AppAdmission;
use crate::credentials::cache::CredentialCache;
use crate::credentials::platform::PlatformCredentials;
use crate::engine_calls::ServedCalls;
use crate::errors::{ApiError, Outcome};
use crate::public::routes::mcp::McpRoute;
use crate::public::routes::protected_resource::ProtectedResource;

// MCP over the service's store, its engine's calls and the platform's credentials, as the service serves it.
pub type ServedMcp = McpRoute<
    StoreReads<PgStore>,
    EditTree<PgStore, ServedCalls>,
    CredentialCache<PlatformCredentials>,
>;

// The routes served beside the sync doors: MCP and its discovery (roadmap-service.md §7.1), and the apps' REST (§8.3).
pub fn router<C: ServerCalls + 'static>(
    mcp: Arc<ServedMcp>,
    protected_resource: Arc<ProtectedResource>,
    app: Arc<AppRoutes<C>>,
) -> Router {
    let mcp_routes = Router::new()
        .route(
            ServedMcp::PATH,
            post(ServedMcp::post)
                .get(ServedMcp::get)
                .delete(ServedMcp::delete)
                .options(ServedMcp::preflight),
        )
        .layer(DefaultBodyLimit::max(ServedMcp::BODY_BYTES))
        .with_state(mcp);
    let discovery = Router::new()
        .route(ProtectedResource::PATH, get(ProtectedResource::get))
        .with_state(protected_resource);
    let app_routes = Router::new()
        .route("/v1/trees/{id}/fork", post(fork_tree::fork_tree::<C>))
        .route(
            "/v1/trees/{id}/progress",
            get(tree_progress::tree_progress::<C>),
        )
        .route(
            "/v1/trees/{id}/activity",
            get(tree_activity::tree_activity::<C>),
        )
        .route("/v1/gallery", get(gallery::gallery::<C>))
        .with_state(app);

    mcp_routes.merge(discovery).merge(app_routes)
}

// What the apps' REST routes act through: the credential admission and one action each.
pub struct AppRoutes<C> {
    admission: AppAdmission<CredentialCache<PlatformCredentials>>,
    fork: ForkTree<PgStore, C>,
    progress: ReadProgress<PgStore>,
    activity: ReadActivity<PgStore, PgActivity>,
    gallery: ReadGallery<PgStore, PgListings, PgForks>,
}

impl<C: ServerCalls> AppRoutes<C> {
    pub fn new(
        admission: AppAdmission<CredentialCache<PlatformCredentials>>,
        fork: ForkTree<PgStore, C>,
        progress: ReadProgress<PgStore>,
        activity: ReadActivity<PgStore, PgActivity>,
        gallery: ReadGallery<PgStore, PgListings, PgForks>,
    ) -> Self {
        Self {
            admission,
            fork,
            progress,
            activity,
            gallery,
        }
    }

    pub fn admission(&self) -> &AppAdmission<CredentialCache<PlatformCredentials>> {
        &self.admission
    }

    pub fn fork(&self) -> &ForkTree<PgStore, C> {
        &self.fork
    }

    pub fn progress(&self) -> &ReadProgress<PgStore> {
        &self.progress
    }

    pub fn activity(&self) -> &ReadActivity<PgStore, PgActivity> {
        &self.activity
    }

    pub fn gallery(&self) -> &ReadGallery<PgStore, PgListings, PgForks> {
        &self.gallery
    }
}

// The apps' REST routes, each by the name its lines carry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppRoute {
    ForkTree,
    TreeProgress,
    TreeActivity,
    Gallery,
}

impl AppRoute {
    pub fn operation(self) -> &'static str {
        match self {
            Self::ForkTree => "roadmap.rest.fork_tree",
            Self::TreeProgress => "roadmap.rest.tree_progress",
            Self::TreeActivity => "roadmap.rest.tree_activity",
            Self::Gallery => "roadmap.rest.gallery",
        }
    }

    // The route's answer, logged once with its outcome, status and time; a failure reaches Sentry, and no body says it.
    pub fn answer(self, began: Instant, answered: Result<Response, ApiError>) -> Response {
        let operation = self.operation();
        let micros = began.elapsed().as_micros();

        let error = match answered {
            Ok(response) => {
                let status = response.status().as_u16();
                tracing::info!(operation, outcome = "ok", status, micros);
                return response;
            }
            Err(error) => error,
        };

        let status = error.status().as_u16();
        let outcome = error.outcome();
        match outcome {
            Outcome::Refused => {
                tracing::info!(operation, outcome = outcome.name(), status, micros, %error);
            }
            Outcome::Transient => {
                tracing::warn!(operation, outcome = outcome.name(), status, micros, %error);
            }
            Outcome::Failed | Outcome::Fault => {
                tracing::error!(operation, outcome = outcome.name(), status, micros, %error);
            }
        }
        (error.status(), Json(ErrorOut::from(&error))).into_response()
    }
}

// A refusal or failure as the apps parse it (C++ JsonReply): its sentence and code, and where a non-root hangs.
#[derive(Serialize)]
pub struct ErrorOut {
    error: String,
    code: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    parent: Option<ParentOut>,
    #[serde(skip_serializing_if = "Option::is_none")]
    root: Option<String>,
}

#[derive(Serialize)]
pub struct ParentOut {
    tree: String,
    step: String,
}

impl From<&ApiError> for ErrorOut {
    fn from(error: &ApiError) -> Self {
        let ApiError::NotARoot { place, root, .. } = error else {
            return Self {
                error: error.sentence().to_owned(),
                code: error.code(),
                parent: None,
                root: None,
            };
        };

        Self {
            error: error.sentence().to_owned(),
            code: error.code(),
            parent: Some(ParentOut {
                tree: place.tree().text(),
                step: place.step().as_str().to_owned(),
            }),
            root: Some(root.text()),
        }
    }
}

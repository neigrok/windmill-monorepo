pub mod block_owner;
pub mod blocks;
pub mod fork_tree;
pub mod gallery;
pub mod tree_activity;
pub mod tree_block;
pub mod tree_progress;
pub mod unblock_owner;

use std::sync::Arc;
use std::time::Instant;

use actions::block_owner::BlockOwner;
use actions::calls::ServerCalls;
use actions::find_blocks::FindBlocks;
use actions::fork_tree::ForkTree;
use actions::list_blocks::ListBlocks;
use actions::read_activity::ReadActivity;
use actions::read_gallery::ReadGallery;
use actions::read_progress::ReadProgress;
use actions::unblock_owner::UnblockOwner;
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use domain::ids::AccountId;
use domain::reads::reader::Reader;
use serde::Serialize;
use service_shell::host::HostCredentials;
use service_shell::public::app_admission::AppAdmission;
use service_shell::public::body::BodyReader;
use service_web::rest::{ErrorOut as FailureOut, RestRoute};
use storage::activity::PgActivity;
use storage::batch::PgBatchWriter;
use storage::blocks::PgBlocks;
use storage::forks::PgForks;
use storage::listings::PgListings;
use sync_postgres::store::PgStore;

use crate::errors::{ApiError, SentError};
use crate::product::ROADMAP;

// The REST the apps read and fork by, served beside the sync doors.
pub fn router<C: ServerCalls + 'static>(app: AppRoutes<C>) -> Router {
    Router::new()
        .route("/v1/trees/{id}/fork", post(fork_tree::fork_tree::<C>))
        .route(
            "/v1/trees/{id}/progress",
            get(tree_progress::tree_progress::<C>),
        )
        .route(
            "/v1/trees/{id}/activity",
            get(tree_activity::tree_activity::<C>),
        )
        .route(
            "/v1/trees/{id}/block",
            get(tree_block::tree_block::<C>)
                .put(block_owner::block_owner::<C>)
                .delete(unblock_owner::unblock_owner::<C>),
        )
        .route("/v1/blocks", get(blocks::blocks::<C>))
        .route("/v1/gallery", get(gallery::gallery::<C>))
        .with_state(Arc::new(app))
}

// An account's blocks: held, listed, pressed on a roadmap and taken back.
pub struct BlockActions {
    find: FindBlocks<PgStore, PgBlocks>,
    list: ListBlocks<PgStore, PgBlocks>,
    block: BlockOwner<PgStore, PgBlocks, PgBatchWriter>,
    unblock: UnblockOwner<PgStore, PgBlocks, PgBatchWriter>,
}

impl BlockActions {
    pub fn new(
        find: FindBlocks<PgStore, PgBlocks>,
        list: ListBlocks<PgStore, PgBlocks>,
        block: BlockOwner<PgStore, PgBlocks, PgBatchWriter>,
        unblock: UnblockOwner<PgStore, PgBlocks, PgBatchWriter>,
    ) -> Self {
        Self {
            find,
            list,
            block,
            unblock,
        }
    }

    pub fn find(&self) -> &FindBlocks<PgStore, PgBlocks> {
        &self.find
    }

    pub fn list(&self) -> &ListBlocks<PgStore, PgBlocks> {
        &self.list
    }

    pub fn block(&self) -> &BlockOwner<PgStore, PgBlocks, PgBatchWriter> {
        &self.block
    }

    pub fn unblock(&self) -> &UnblockOwner<PgStore, PgBlocks, PgBatchWriter> {
        &self.unblock
    }
}

// What the apps' REST routes act through: the credential admission, the fork's bodies and one action each.
pub struct AppRoutes<C> {
    admission: AppAdmission<HostCredentials>,
    fork_bodies: BodyReader,
    fork: ForkTree<PgStore, C>,
    progress: ReadProgress<PgStore>,
    activity: ReadActivity<PgStore, PgActivity>,
    gallery: ReadGallery<PgStore, PgListings, PgForks>,
    blocks: BlockActions,
}

impl<C: ServerCalls> AppRoutes<C> {
    pub fn new(
        admission: AppAdmission<HostCredentials>,
        fork_bodies: BodyReader,
        fork: ForkTree<PgStore, C>,
        progress: ReadProgress<PgStore>,
        activity: ReadActivity<PgStore, PgActivity>,
        gallery: ReadGallery<PgStore, PgListings, PgForks>,
        blocks: BlockActions,
    ) -> Self {
        Self {
            admission,
            fork_bodies,
            fork,
            progress,
            activity,
            gallery,
            blocks,
        }
    }

    pub fn admission(&self) -> &AppAdmission<HostCredentials> {
        &self.admission
    }

    // Whom a read answers: the account the request's credential names, with the owners it blocked, or anyone.
    pub async fn reader(&self, headers: &HeaderMap) -> Result<Reader, ApiError> {
        let Some(admitted) = self.admission.admit(headers).await? else {
            return Ok(Reader::Anonymous);
        };

        let account = AccountId::new(admitted.account().as_str());
        let blocks = self.blocks.find().run(&account).await?;

        Ok(Reader::new(account, blocks))
    }

    // The account the request's credential names; anyone else is told what to sign in for.
    pub async fn signed_in(
        &self,
        headers: &HeaderMap,
        to: &'static str,
    ) -> Result<AccountId, ApiError> {
        let Some(admitted) = self.admission.admit(headers).await? else {
            return Err(SentError::SignedOut { to }.into());
        };

        Ok(AccountId::new(admitted.account().as_str()))
    }

    pub fn fork_bodies(&self) -> &BodyReader {
        &self.fork_bodies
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

    pub fn blocks(&self) -> &BlockActions {
        &self.blocks
    }
}

// The apps' REST routes, each by the name its lines carry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppRoute {
    ForkTree,
    TreeProgress,
    TreeActivity,
    Gallery,
    BlockOwner,
    UnblockOwner,
    TreeBlock,
    Blocks,
}

impl AppRoute {
    pub fn route(self) -> RestRoute {
        let name = match self {
            Self::ForkTree => "fork_tree",
            Self::TreeProgress => "tree_progress",
            Self::TreeActivity => "tree_activity",
            Self::Gallery => "gallery",
            Self::BlockOwner => "block_owner",
            Self::UnblockOwner => "unblock_owner",
            Self::TreeBlock => "tree_block",
            Self::Blocks => "blocks",
        };

        RestRoute::new(ROADMAP.service(), name)
    }

    // The route's answer, logged once; a roadmap that had to be a root is told where it hangs.
    pub fn answer(self, began: Instant, answered: Result<Response, ApiError>) -> Response {
        match answered {
            Ok(response) => self.route().answer(began, Ok(response)),
            Err(error) => {
                self.route().log(began, error.failure());
                ErrorOut::from(&error).into_response()
            }
        }
    }
}

// A refusal or failure as the apps parse it (C++ JsonReply): its sentence and code, and where a non-root hangs.
#[derive(Serialize)]
pub struct ErrorOut {
    #[serde(flatten)]
    failure: FailureOut,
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
        let parent = error.hangs().map(|hangs| ParentOut {
            tree: hangs.parent().tree().text(),
            step: hangs.parent().step().as_str().to_owned(),
        });

        Self {
            failure: FailureOut::new(ROADMAP.service(), error.failure()),
            parent,
            root: error.hangs().map(|hangs| hangs.root().text()),
        }
    }
}

impl IntoResponse for ErrorOut {
    fn into_response(self) -> Response {
        (self.failure.status(), Json(self)).into_response()
    }
}

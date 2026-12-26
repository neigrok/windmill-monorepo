use std::sync::Arc;
use std::time::Instant;

use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use product_gym::commands::share_log::ShareLog;
use product_gym::ids::{AccountId, LogShareId};
use product_gym::share::{ShareMode, ShareScope};
use product_gym::time::{EpochMillis, Period};
use rest::log_share::LogShareOut;
use serde::Deserialize;
use sync_core::limits::ByteCount;
use sync_http::head::Peer;
use sync_server::client::Client;

use crate::errors::{ApiError, SentError};
use crate::public::routes::{AppRoute, AppRoutes};

// A link to the log as its owner asks for it, under an id of the owner's making: sent again, it is the same link.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LogShareIn {
    id: String,
    mode: ShareModeIn,
    scope: ShareScopeIn,
    from: Option<u64>,
    until: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ShareModeIn {
    Snapshot,
    Live,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ShareScopeIn {
    All,
    Range,
}

impl LogShareIn {
    // Far past any link asked for: an id, two words and two instants.
    pub const BODY_BYTES: ByteCount = ByteCount::new(4 * 1024);

    pub fn new(body: &[u8]) -> Result<LogShareIn, SentError> {
        serde_json::from_slice(body).map_err(SentError::Body)
    }

    pub fn asked(&self) -> Result<ShareLog, SentError> {
        let id = LogShareId::new(&self.id)?;
        let mode = match self.mode {
            ShareModeIn::Snapshot => ShareMode::Snapshot,
            ShareModeIn::Live => ShareMode::Live,
        };
        let scope = match (&self.scope, self.from, self.until) {
            (ShareScopeIn::All, None, None) => ShareScope::All,
            (ShareScopeIn::All, _, _) => return Err(SentError::RangeOfAll),
            (ShareScopeIn::Range, Some(from), Some(until)) => ShareScope::Range(Period::new(
                EpochMillis::new(from),
                EpochMillis::new(until),
            )?),
            (ShareScopeIn::Range, _, _) => return Err(SentError::RangeUnbounded),
        };

        Ok(ShareLog::new(id, mode, scope))
    }
}

// `POST /gym/v1/log-shares`: a link to the log, frozen as it stands or live.
pub async fn create_log_share(
    State(routes): State<Arc<AppRoutes>>,
    Extension(peer): Extension<Peer>,
    request: Request,
) -> Response {
    let began = Instant::now();
    let (head, body) = request.into_parts();
    let mut body = body.into_data_stream();

    let answered: Result<Response, ApiError> = async {
        let account = routes.admit(&head.headers).await?;
        let owner = AccountId::new(account.as_str());

        let held = routes.bodies().read(Client::Account(account), &mut body).await?;
        let asked = LogShareIn::new(held.bytes())?.asked()?;
        // Let go once it is parsed: the write takes a share of the same account's room.
        drop(held);

        let made = routes.share_log().run(&owner, asked).await?;
        let made = AppRoutes::done(made)?;

        let made = LogShareOut::new(&made, routes.origin());
        Ok((StatusCode::CREATED, Json(made)).into_response())
    }
    .await;

    if answered.is_err() {
        routes.bodies().discard(peer, &head.headers, &mut body).await;
    }
    AppRoute::CreateLogShare.answer(began, answered)
}

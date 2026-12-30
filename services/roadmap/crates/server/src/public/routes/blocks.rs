use std::sync::Arc;
use std::time::Instant;

use actions::calls::ServerCalls;
use axum::Json;
use axum::extract::{RawQuery, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use domain::blocks::BlocksAsk;
use domain::errors::AskError;
use rest::blocks::BlocksOut;
use url::form_urlencoded;

use crate::errors::ApiError;
use crate::public::routes::{AppRoute, AppRoutes};

// The list's query: how many blocks to skip and how many to answer; the last of a name repeated counts.
pub struct BlocksIn {
    offset: Option<String>,
    limit: Option<String>,
}

impl BlocksIn {
    pub fn new(query: Option<&str>) -> BlocksIn {
        let mut asked = BlocksIn {
            offset: None,
            limit: None,
        };
        for (name, value) in form_urlencoded::parse(query.unwrap_or_default().as_bytes()) {
            match name.as_ref() {
                "offset" => asked.offset = Some(value.into_owned()),
                "limit" => asked.limit = Some(value.into_owned()),
                _ => {}
            }
        }

        asked
    }

    pub fn asked(&self) -> Result<BlocksAsk, AskError> {
        BlocksAsk::new(self.offset.as_deref(), self.limit.as_deref())
    }
}

// `GET /v1/blocks?offset&limit`: a page of the caller's blocks, newest first, each by the roadmap it was pressed on.
pub async fn blocks<C: ServerCalls>(
    State(routes): State<Arc<AppRoutes<C>>>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> Response {
    let began = Instant::now();

    let answered: Result<Response, ApiError> = async {
        let asked = BlocksIn::new(query.as_deref()).asked()?;
        let account = routes.signed_in(&headers, "see your blocks").await?;

        let page = routes.blocks().list().run(&account, asked).await?;

        Ok(Json(BlocksOut::from(page)).into_response())
    }
    .await;

    AppRoute::Blocks.answer(began, answered)
}

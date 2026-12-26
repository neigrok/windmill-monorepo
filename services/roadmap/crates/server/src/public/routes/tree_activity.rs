use std::sync::Arc;
use std::time::Instant;

use actions::calls::ServerCalls;
use axum::Json;
use axum::extract::{Path, RawQuery, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use product_roadmap::errors::AskError;
use product_roadmap::ids::TreeId;
use product_roadmap::reads::activity::ActivityAsk;
use rest::tree_activity::ActivityOut;
use url::form_urlencoded;

use crate::errors::{ApiError, SentError};
use crate::public::routes::{AppRoute, AppRoutes};

// The feed's query: the seq it read last and how many of the latest events after it; the last of a name repeated counts.
pub struct ActivityIn {
    since: Option<String>,
    limit: Option<String>,
}

impl ActivityIn {
    pub fn new(query: Option<&str>) -> ActivityIn {
        let mut asked = ActivityIn {
            since: None,
            limit: None,
        };
        for (name, value) in form_urlencoded::parse(query.unwrap_or_default().as_bytes()) {
            match name.as_ref() {
                "since" => asked.since = Some(value.into_owned()),
                "limit" => asked.limit = Some(value.into_owned()),
                _ => {}
            }
        }

        asked
    }

    pub fn asked(&self) -> Result<ActivityAsk, AskError> {
        ActivityAsk::new(self.since.as_deref(), self.limit.as_deref())
    }
}

// `GET /v1/trees/{id}/activity?since&limit`: one range read of the tree's rows, told by the roadmap as it stands.
pub async fn tree_activity<C: ServerCalls>(
    State(routes): State<Arc<AppRoutes<C>>>,
    Path(id): Path<String>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> Response {
    let began = Instant::now();

    let answered: Result<Response, ApiError> = async {
        let asked = ActivityIn::new(query.as_deref()).asked()?;
        let reader = routes.reader(&headers).await?;
        let tree = TreeId::new(&id).map_err(|_| SentError::Tree(id.clone()))?;

        let events = routes.activity().run(&reader, tree, asked).await?;

        Ok(Json(ActivityOut::from(events)).into_response())
    }
    .await;

    AppRoute::TreeActivity.answer(began, answered)
}

use std::sync::Arc;
use std::time::Instant;

use actions::calls::ServerCalls;
use axum::Json;
use axum::extract::{Path, RawQuery, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use domain::ids::TreeId;
use domain::reads::activity::{ActivityAsk, ActivityEvent};
use serde::Serialize;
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
}

// The events after the asked seq, oldest first, as the web's activity log reads them.
#[derive(Serialize)]
pub struct ActivityOut {
    events: Vec<EventOut>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EventOut {
    id: String,
    seq: u64,
    at: u64,
    actor: String,
    verb: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    node_id: Option<String>,
    label: String,
    kind: &'static str,
    summary: String,
}

impl From<&ActivityEvent> for EventOut {
    fn from(event: &ActivityEvent) -> Self {
        let told = event.first();

        Self {
            id: event.seq().value().to_string(),
            seq: event.seq().value(),
            at: event.at().millis(),
            actor: event.actor().to_owned(),
            verb: told.verb().name(),
            node_id: told.step().map(|step| step.as_str().to_owned()),
            label: told.label().to_owned(),
            kind: told.kind().map_or("", |hue| hue.name()),
            summary: event.summary().to_owned(),
        }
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
        let sent = ActivityIn::new(query.as_deref());
        let asked = ActivityAsk::new(sent.since.as_deref(), sent.limit.as_deref())?;
        let reader = routes.admission().admit(&headers).await?;
        let tree = TreeId::new(&id).map_err(|_| SentError::Tree(id.clone()))?;

        let events = routes.activity().run(&reader, tree, asked).await?;

        let events = events.iter().map(EventOut::from).collect();
        Ok(Json(ActivityOut { events }).into_response())
    }
    .await;

    AppRoute::TreeActivity.answer(began, answered)
}

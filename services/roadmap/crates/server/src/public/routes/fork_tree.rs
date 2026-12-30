use std::sync::Arc;
use std::time::Instant;

use actions::calls::ServerCalls;
use axum::extract::{Path, Request, State};
use axum::http::header::CONTENT_TYPE;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use domain::ids::{AccountId, RequestId, TreeId};
use domain::plans::fork::ForkRequest;
use domain::plans::planned::{Caller, Grant};
use domain::values::TreeTitle;
use rest::fork_tree::ForkOut;
use serde::Deserialize;
use sync_core::limits::ByteCount;
use sync_http::head::Peer;
use sync_server::client::Client;

use crate::errors::{ApiError, SentError};
use crate::public::routes::{AppRoute, AppRoutes};

// The fork asked: its request id, unless the Idempotency-Key carries it, and the copy's id and title; empty is unsent.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForkTreeIn {
    request_id: Option<String>,
    id: Option<String>,
    title: Option<String>,
}

impl ForkTreeIn {
    pub const IDEMPOTENCY_KEY: &str = "idempotency-key";
    pub const JSON: &str = "application/json";
    // Far past any fork: an id, a request id and a title.
    pub const BODY_BYTES: ByteCount = ByteCount::new(2 * 1024 * 1024);

    // A JSON object, sent as JSON as both apps send it.
    pub fn new(headers: &HeaderMap, body: &[u8]) -> Result<ForkTreeIn, SentError> {
        let sent = headers.get(CONTENT_TYPE).map(|value| String::from_utf8_lossy(value.as_bytes()));
        let media = sent.as_deref().and_then(|sent| sent.split(';').next()).map(str::trim);
        if !media.is_some_and(|media| media.eq_ignore_ascii_case(ForkTreeIn::JSON)) {
            return Err(SentError::ContentType {
                sent: sent.map(|sent| sent.into_owned()),
            });
        }

        serde_json::from_slice(body).map_err(SentError::Body)
    }

    // The body's `requestId` or the Idempotency-Key, the same id where both are sent: one fork however often it is sent.
    pub fn request(&self, headers: &HeaderMap) -> Result<RequestId, SentError> {
        let body = self.request_id.as_deref().filter(|sent| !sent.is_empty());
        let header = match headers.get(ForkTreeIn::IDEMPOTENCY_KEY) {
            None => None,
            Some(value) => Some(value.to_str().map_err(|_| SentError::KeyNotText)?),
        };
        let header = header.filter(|sent| !sent.is_empty());

        let sent = match (body, header) {
            (None, None) => return Err(SentError::NoRequest),
            (Some(body), Some(header)) if body != header => {
                return Err(SentError::RequestsDiffer {
                    body: body.to_owned(),
                    header: header.to_owned(),
                });
            }
            (Some(sent), _) | (None, Some(sent)) => sent,
        };

        RequestId::new(sent).map_err(SentError::Request)
    }

    pub fn asked(&self, source: TreeId) -> Result<ForkRequest, SentError> {
        let asked = ForkRequest::new(source);
        let asked = match self.id.as_deref().filter(|sent| !sent.is_empty()) {
            None => asked,
            Some(id) => asked.with_id(TreeId::new(id).map_err(SentError::CopyId)?),
        };
        let asked = match self.title.as_deref().filter(|sent| !sent.is_empty()) {
            None => asked,
            Some(title) => asked.with_title(TreeTitle::new(title).map_err(SentError::CopyTitle)?),
        };

        Ok(asked)
    }
}

// `POST /v1/trees/{id}/fork`: the signed-in caller's copy of a readable root's branch, a resend answering the same copy.
pub async fn fork_tree<C: ServerCalls>(
    State(routes): State<Arc<AppRoutes<C>>>,
    Path(id): Path<String>,
    Extension(peer): Extension<Peer>,
    request: Request,
) -> Response {
    let began = Instant::now();
    let (head, body) = request.into_parts();
    let headers = &head.headers;
    let mut body = body.into_data_stream();

    let answered: Result<Response, ApiError> = async {
        let Some(admitted) = routes.admission().admit(headers).await? else {
            return Err(SentError::SignedOut { to: "fork" }.into());
        };
        let account = AccountId::new(admitted.account().as_str());

        let client = Client::Account(admitted.account().clone());
        let held = routes.fork_bodies().read(client, &mut body).await?;
        let source = TreeId::new(&id).map_err(|_| SentError::Tree(id.clone()))?;
        let sent = ForkTreeIn::new(headers, held.bytes())?;
        // Let go once it is parsed: the fork takes a share of the same account's room.
        drop(held);

        let request = sent.request(headers)?;
        let asked = sent.asked(source)?;
        let blocks = routes.blocks().find().run(&account).await?;
        let caller = Caller::new(account, &Grant::all()).with_blocks(blocks);
        let forked = routes.fork().run(&caller, &request, &asked).await?;

        Ok((StatusCode::CREATED, Json(ForkOut::from(forked))).into_response())
    }
    .await;

    if answered.is_err() {
        routes.fork_bodies().discard(peer, headers, &mut body).await;
    }
    AppRoute::ForkTree.answer(began, answered)
}

#[cfg(test)]
mod tests {
    use actions::errors::{ForkFailure, StoredFailure};
    use axum::http::HeaderValue;
    use serde_json::{Value, json};
    use service_process::telemetry::CapturedLines;

    use super::*;

    #[test]
    fn a_stored_failure_is_answered_as_failed_for_good_and_reported() {
        let captured = CapturedLines::new();
        let _installed = captured.install();
        let request = RequestId::new("fork-1").unwrap();
        let stored = ForkFailure::Stored(StoredFailure::new(request, Some("forbidden")));

        let answer = AppRoute::ForkTree.answer(Instant::now(), Err(ApiError::from(stored)));

        let mut logged: Value = serde_json::from_str(captured.lines().trim()).unwrap();
        let logged = logged.as_object_mut().unwrap();
        logged.remove("timestamp");
        logged.remove("micros");
        assert_eq!(answer.status(), StatusCode::CONFLICT);
        assert_eq!(
            Value::Object(logged.clone()),
            json!({
                "level": "ERROR",
                "operation": "roadmap.rest.fork_tree",
                "outcome": "failed",
                "status": 409,
                "error": "the fork's request fork-1 holds a refusal no fork makes, `forbidden`: the fork failed for good",
            })
        );
    }

    #[test]
    fn a_fork_names_its_request_by_the_body_or_the_idempotency_key_and_refuses_two_that_differ() {
        let unkeyed = || {
            let mut headers = HeaderMap::new();
            headers.insert(
                CONTENT_TYPE,
                HeaderValue::from_static("application/json; charset=utf-8"),
            );
            headers
        };
        let keyed = |key: &str| {
            let mut headers = unkeyed();
            headers.insert(
                ForkTreeIn::IDEMPOTENCY_KEY,
                HeaderValue::from_str(key).unwrap(),
            );
            headers
        };
        let asked = |body: &str, headers: &HeaderMap| {
            let sent = ForkTreeIn::new(headers, body.as_bytes()).unwrap();
            match sent.request(headers) {
                Ok(request) => request.as_str().to_owned(),
                Err(refused) => refused.to_string(),
            }
        };
        let unkeyed = unkeyed();
        let untyped = ForkTreeIn::new(&HeaderMap::new(), br#"{"requestId": "fork-1"}"#).err();
        let mut form = HeaderMap::new();
        form.insert(
            CONTENT_TYPE,
            HeaderValue::from_static("application/x-www-form-urlencoded"),
        );
        let formed = ForkTreeIn::new(&form, b"requestId=fork-1").err();

        let answers = [
            asked("{}", &keyed("fork-1")),
            asked(r#"{"requestId": "fork-1"}"#, &unkeyed),
            asked(r#"{"requestId": "fork-1"}"#, &keyed("fork-1")),
            asked(r#"{"requestId": "", "id": ""}"#, &keyed("fork-1")),
            asked(r#"{"requestId": "fork-1"}"#, &keyed("fork-2")),
            asked(r#"{"requestId": ""}"#, &keyed("")),
        ];

        assert_eq!(
            answers,
            [
                "fork-1",
                "fork-1",
                "fork-1",
                "fork-1",
                "the body's requestId fork-1 and the Idempotency-Key fork-2 name two requests: send one, or the same id in both",
                "send a requestId in the body or an Idempotency-Key header: a fork is made once for each request id",
            ]
        );
        assert_eq!(
            [untyped.map(|refused| refused.to_string()), formed.map(|refused| refused.to_string())],
            [
                Some("a fork is sent as JSON, with Content-Type: application/json; got no Content-Type".to_owned()),
                Some(
                    "a fork is sent as JSON, with Content-Type: application/json; got application/x-www-form-urlencoded"
                        .to_owned()
                ),
            ]
        );
    }
}

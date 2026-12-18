use std::sync::Arc;
use std::time::Instant;

use actions::calls::ServerCalls;
use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use domain::ids::{Entropy, RequestId, TreeId};
use domain::plans::fork::{ForkRequest, Forked};
use domain::plans::planned::{Grant, Reader};
use domain::values::TreeTitle;
use serde::{Deserialize, Serialize};
use sync_server::ports::clock::Entropy as _;

use crate::clock::OsEntropy;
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

    // An empty body asks the fork with nothing but the header's key.
    pub fn new(body: &[u8]) -> Result<ForkTreeIn, SentError> {
        if body.is_empty() {
            return Ok(ForkTreeIn {
                request_id: None,
                id: None,
                title: None,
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

// The root's copy, under `data` as the web and the iPhone read it.
#[derive(Serialize)]
pub struct ForkOut {
    data: ForkedOut,
}

#[derive(Serialize)]
pub struct ForkedOut {
    id: String,
}

impl From<Forked> for ForkOut {
    fn from(forked: Forked) -> Self {
        Self {
            data: ForkedOut {
                id: forked.tree().text(),
            },
        }
    }
}

// `POST /v1/trees/{id}/fork`: the signed-in caller's copy of a readable root's branch, a resend answering the same copy.
pub async fn fork_tree<C: ServerCalls>(
    State(routes): State<Arc<AppRoutes<C>>>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let began = Instant::now();

    let answered: Result<Response, ApiError> = async {
        let Reader::Account(caller) = routes.admission().admit(&headers).await? else {
            return Err(SentError::SignedOut.into());
        };
        let source = TreeId::new(&id).map_err(|_| SentError::Tree(id.clone()))?;
        let sent = ForkTreeIn::new(&body)?;
        let request = sent.request(&headers)?;
        let asked = sent.asked(source)?;

        let mut entropy = [0; 16];
        OsEntropy.fill(&mut entropy);
        let forked = routes
            .fork()
            .run(
                &caller,
                &Grant::all(),
                &request,
                Entropy::new(entropy),
                &asked,
            )
            .await?;

        Ok((StatusCode::CREATED, Json(ForkOut::from(forked))).into_response())
    }
    .await;

    AppRoute::ForkTree.answer(began, answered)
}

#[cfg(test)]
mod tests {
    use axum::http::HeaderValue;

    use super::*;

    #[test]
    fn a_fork_names_its_request_by_the_body_or_the_idempotency_key_and_refuses_two_that_differ() {
        let keyed = |key: &str| {
            let mut headers = HeaderMap::new();
            headers.insert(
                ForkTreeIn::IDEMPOTENCY_KEY,
                HeaderValue::from_str(key).unwrap(),
            );
            headers
        };
        let unkeyed = HeaderMap::new();
        let asked = |body: &str, headers: &HeaderMap| {
            let sent = ForkTreeIn::new(body.as_bytes()).unwrap();
            match sent.request(headers) {
                Ok(request) => request.as_str().to_owned(),
                Err(refused) => refused.to_string(),
            }
        };

        let answers = [
            asked("", &keyed("fork-1")),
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
    }
}

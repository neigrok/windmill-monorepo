use std::time::{Duration, Instant};

use axum::body::{Body, Bytes};
use axum::http::header::{CONTENT_TYPE, RETRY_AFTER};
use axum::http::{HeaderMap, Response as Answer, StatusCode};
use axum::response::Response;
use reqwest::redirect::Policy;
use reqwest::{Client, RequestBuilder};
use serde_json::json;
use tokio::time::{sleep, timeout};

use crate::errors::{Lost, Refused, Unanswered};
use crate::joined::Told;
use crate::products::Product;

// The products' services, asked over their internal listeners, each with what the caller says who it is by.
pub struct Relay {
    client: Client,
    reach: Duration,
}

impl Relay {
    pub const OPERATION: &str = "gateway.mcp.relay";

    // How long a service that is down is tried for, so that a deploy's restart is a wait and not a refusal.
    pub const REACH: Duration = Duration::from_secs(10);
    pub const AGAIN: Duration = Duration::from_millis(250);
    pub const CONNECT: Duration = Duration::from_secs(2);

    // How long an answer is waited for once its request is sent: with the reach before it, less than the minute a connection has.
    pub const ANSWER: Duration = Duration::from_secs(45);

    // Each request has a connection of its own, since one kept for the next could close under a call already sent. A bearer goes to the service alone, so no redirect and no proxy is followed.
    pub fn new(reach: Duration) -> Result<Self, reqwest::Error> {
        let client = Client::builder()
            .connect_timeout(Self::CONNECT)
            .pool_max_idle_per_host(0)
            .redirect(Policy::none())
            .no_proxy()
            .build()?;

        Ok(Self { client, reach })
    }

    // Tried until the service is reached and sent once: a call that was sent may have run, so it is never sent again.
    pub async fn send(
        &self,
        product: &Product,
        method: &'static str,
        authorization: &HeaderMap,
        body: &Bytes,
    ) -> Result<Response, Unanswered> {
        let began = Instant::now();

        let lost = loop {
            let request = self.request(product, authorization, body);
            match timeout(Self::ANSWER, request.send()).await {
                Ok(Ok(answer)) => return Ok(Self::relayed(answer.into())),
                Ok(Err(error)) if error.is_connect() && began.elapsed() < self.reach => {
                    sleep(Self::AGAIN).await;
                }
                Ok(Err(error)) if error.is_connect() => break Lost::NotReached,
                Ok(Err(_)) | Err(_) => break Lost::AnswerLost,
            }
        };

        Self::report(product, method, lost.outcome(), began);
        Err(Unanswered::new(product, lost))
    }

    // A question changes nothing, so it is asked again until the service answers; none where it did not in time.
    pub async fn ask(
        &self,
        product: &Product,
        method: &'static str,
        authorization: &HeaderMap,
    ) -> Result<Option<Told>, Refused> {
        let began = Instant::now();
        let question = json!({"id": 1, "jsonrpc": "2.0", "method": method}).to_string();
        let question = Bytes::from(question);

        let asking = async {
            loop {
                let asked = self.request(product, authorization, &question).send().await;
                match asked {
                    Ok(answer) if answer.status() != StatusCode::SERVICE_UNAVAILABLE => {
                        let status = answer.status();
                        if let Ok(body) = answer.bytes().await {
                            return (status, body);
                        }
                    }
                    Ok(_) | Err(_) => {}
                }
                sleep(Self::AGAIN).await;
            }
        };
        let Ok((status, body)) = timeout(self.reach, asking).await else {
            Self::report(product, method, "no-answer", began);
            return Ok(None);
        };

        if status == StatusCode::UNAUTHORIZED {
            return Err(Refused::Unauthorized(body));
        }
        let told = Told::new(&body).filter(|_| status == StatusCode::OK);
        if told.is_none() {
            Self::report(product, method, "unreadable", began);
        }
        Ok(told)
    }

    pub fn request(
        &self,
        product: &Product,
        authorization: &HeaderMap,
        body: &Bytes,
    ) -> RequestBuilder {
        self.client
            .post(product.endpoint().clone())
            .headers(authorization.clone())
            .header(CONTENT_TYPE, "application/json")
            .body(body.clone())
    }

    // The service's answer as it came, its body passed on as it arrives.
    pub fn relayed(answer: Answer<reqwest::Body>) -> Response {
        let (head, body) = answer.into_parts();

        let mut relayed = Response::new(Body::new(body));
        *relayed.status_mut() = head.status;
        for name in [CONTENT_TYPE, RETRY_AFTER] {
            if let Some(value) = head.headers.get(&name) {
                relayed.headers_mut().insert(name, value.clone());
            }
        }
        relayed
    }

    pub fn report(product: &Product, method: &'static str, outcome: &'static str, began: Instant) {
        tracing::error!(
            operation = Self::OPERATION,
            method,
            product = product.name(),
            outcome,
            duration_ms = began.elapsed().as_millis() as u64,
            "a service has no answer for the gateway"
        );
    }
}

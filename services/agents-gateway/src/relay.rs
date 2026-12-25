use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::http::header::{AUTHORIZATION, CONTENT_TYPE, HOST, RETRY_AFTER};
use axum::http::{HeaderValue, Request, Response as Answer, StatusCode};
use axum::response::Response;
use http_body_util::{BodyExt, LengthLimitError, Limited};
use hyper::body::Incoming;
use hyper::client::conn::http1::Builder;
use hyper_util::rt::TokioIo;
use serde_json::json;
use sync_core::limits::ByteCount;
use tokio::net::TcpStream;
use tokio::time::{Instant, sleep, sleep_until, timeout, timeout_at};

use crate::errors::{Lost, Refused, Unanswered};
use crate::joined::Told;
use crate::message::Asked;
use crate::products::Product;
use crate::waits::Waits;

// One exchange with an agent, as the services are asked for it: the bearer it came with, and when its answer is given up.
#[derive(Clone, Debug)]
pub struct Exchange {
    bearer: HeaderValue,
    due: Instant,
}

impl Exchange {
    pub fn new(bearer: HeaderValue, due: Instant) -> Self {
        Self { bearer, due }
    }
}

// The products' services, asked over their internal listeners, each with what the caller says who it is by.
pub struct Relay {
    waits: Waits,
}

impl Relay {
    pub const OPERATION: &str = "gateway.mcp.relay";

    pub const CONNECT: Duration = Duration::from_secs(2);

    // How long before a service is tried again, twice as long each time.
    pub const AGAIN: Duration = Duration::from_millis(250);
    pub const AGAIN_MOST: Duration = Duration::from_secs(2);

    // How much of an answer is read at once: with its client not reading, no more than a few such pieces wait here, however long it is.
    pub const PIECE: ByteCount = ByteCount::new(16 * 1024);

    // The longest a service's list is read, several times what one is.
    pub const MOST_TOLD: ByteCount = ByteCount::new(256 * 1024);

    pub fn new(waits: Waits) -> Self {
        Self { waits }
    }

    // Tried until the service is reached and sent once: a call that was sent may have run, so it is never sent again.
    pub async fn send(
        &self,
        product: &Product,
        asked: &Asked,
        exchange: &Exchange,
        body: &Bytes,
    ) -> Result<Response, Unanswered> {
        let began = Instant::now();
        let reached_by = began + asked.patience(&self.waits);
        let mut again = Self::AGAIN;

        let lost = loop {
            let trying = Self::try_once(product, exchange, body);
            let tried = timeout_at(exchange.due, trying).await;
            match tried.unwrap_or(Err(Lost::AnswerLost)) {
                Ok(answer) => return Ok(Self::relayed(product, asked.name(), began, answer)),
                Err(Lost::NotReached) if Instant::now() < reached_by => {
                    sleep_until(reached_by.min(Instant::now() + again)).await;
                    again = Self::AGAIN_MOST.min(again * 2);
                }
                Err(lost) => break lost,
            }
        };

        Self::report(product, asked.name(), lost.outcome(), began);
        Err(Unanswered::new(product, lost))
    }

    // A question changes nothing, so it is asked again until the service answers; none where it did not in time.
    pub async fn ask(
        &self,
        product: &Product,
        asked: &Asked,
        exchange: &Exchange,
    ) -> Result<Option<Told>, Refused> {
        let began = Instant::now();
        let method = asked.name();
        let question = json!({"id": 1, "jsonrpc": "2.0", "method": method}).to_string();
        let question = Bytes::from(question);

        let asking = async {
            let mut again = Self::AGAIN;
            loop {
                let answer = Self::try_once(product, exchange, &question).await;
                if let Ok(answer) = answer
                    && answer.status() != StatusCode::SERVICE_UNAVAILABLE
                {
                    let status = answer.status();
                    let told = Limited::new(answer.into_body(), Self::MOST_TOLD.get());
                    match told.collect().await {
                        Ok(body) => return (status, body.to_bytes()),
                        // It would be as long asked again, so it tells nothing.
                        Err(error) if error.is::<LengthLimitError>() => {
                            return (status, Bytes::new());
                        }
                        Err(_) => {}
                    }
                }
                sleep(again).await;
                again = Self::AGAIN_MOST.min(again * 2);
            }
        };
        let Ok((status, body)) = timeout(asked.patience(&self.waits), asking).await else {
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

    // On a connection of its own, since one kept for the next could close under a call already sent. The bearer goes to that service alone: nothing here follows a redirect or knows a proxy.
    pub async fn try_once(
        product: &Product,
        exchange: &Exchange,
        body: &Bytes,
    ) -> Result<Answer<Incoming>, Lost> {
        let connecting = TcpStream::connect(product.authority());
        let Ok(Ok(stream)) = timeout(Self::CONNECT, connecting).await else {
            return Err(Lost::NotReached);
        };
        stream.set_nodelay(true).map_err(|_| Lost::NotReached)?;
        let speaking =
            Builder::new().max_buf_size(Self::PIECE.get()).handshake(TokioIo::new(stream)).await;
        let Ok((mut service, connection)) = speaking else {
            return Err(Lost::NotReached);
        };
        // It ends with its answer, or as soon as no one waits for one; how it ends the answer tells.
        tokio::spawn(connection);

        let request = Request::post(Product::ENDPOINT)
            .header(HOST, product.authority())
            .header(AUTHORIZATION, exchange.bearer.clone())
            .header(CONTENT_TYPE, "application/json")
            .body(Body::from(body.clone()));
        let Ok(request) = request else {
            unreachable!("a product's authority is one a url had");
        };
        service.send_request(request).await.map_err(|_| Lost::AnswerLost)
    }

    // The service's answer as it came, its body passed on as it arrives. Where that breaks off, its client has the head and can be told nothing more, so the report is all there is.
    pub fn relayed(
        product: &Product,
        method: &'static str,
        began: Instant,
        answer: Answer<Incoming>,
    ) -> Response {
        let (head, body) = answer.into_parts();
        let product = product.clone();
        let body = body.map_err(move |error| {
            Self::report(&product, method, Lost::AnswerLost.outcome(), began);
            error
        });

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

use std::time::Instant;

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use service_web::failure::{Failure, Sender};
use sync_core::limits::ByteCount;

use crate::product::Product;

// One internal door, by the name its lines carry: `garden.internal.put_account` is `put_account`'s.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InternalDoor {
    product: Product,
    name: &'static str,
}

impl InternalDoor {
    // The longest body a door reads: many times the longest the platform sends.
    pub const BODY_BYTES: ByteCount = ByteCount::new(2 * 1024 * 1024);

    pub fn new(product: Product, name: &'static str) -> Self {
        Self { product, name }
    }

    pub fn operation(self) -> String {
        self.product.operation(&format!("internal.{}", self.name))
    }

    // The door's answer, logged once with its outcome, status and time; a fault reaches Sentry, and no body says it.
    pub fn answer<E>(self, began: Instant, answered: Result<Response, E>) -> Response
    where
        Failure: From<E>,
    {
        let operation = self.operation();
        let micros = began.elapsed().as_micros();

        match answered {
            Ok(response) => {
                let status = response.status().as_u16();
                tracing::info!(operation, outcome = "ok", status, micros);
                response
            }
            Err(error) => {
                let failure = Failure::from(error);
                failure.log(&operation, Sender::Service, micros);
                InternalErrorOut::new(self.product, &failure).into_response()
            }
        }
    }
}

// A failure as its answer tells it: its code, and a sentence that never says what failed.
#[derive(Serialize)]
pub struct InternalErrorOut {
    #[serde(skip)]
    status: StatusCode,
    code: &'static str,
    error: String,
}

impl InternalErrorOut {
    pub fn new(product: Product, failure: &Failure) -> Self {
        Self {
            status: failure.status(),
            code: failure.code(),
            error: failure.sentence(product.service(), Sender::Service),
        }
    }
}

impl IntoResponse for InternalErrorOut {
    fn into_response(self) -> Response {
        (self.status, Json(self)).into_response()
    }
}

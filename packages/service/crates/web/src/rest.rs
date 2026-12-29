use std::time::Instant;

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Serialize;

use crate::failure::{Failure, Sender};
use crate::service_name::ServiceName;

// One of a service's REST routes for the apps, by the name its lines carry: `garden.rest.gallery` is `gallery`'s.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RestRoute {
    service: ServiceName,
    name: &'static str,
}

impl RestRoute {
    pub fn new(service: ServiceName, name: &'static str) -> Self {
        Self { service, name }
    }

    pub fn operation(self) -> String {
        self.service.operation(&format!("rest.{}", self.name))
    }

    // The route's answer, logged once with its outcome, status and time; a failure reaches Sentry, and no body says it.
    pub fn answer(self, began: Instant, answered: Result<Response, Failure>) -> Response {
        match answered {
            Ok(response) => {
                let operation = self.operation();
                let status = response.status().as_u16();
                let micros = began.elapsed().as_micros();
                tracing::info!(operation, outcome = "ok", status, micros);
                response
            }
            Err(failure) => {
                self.log(began, &failure);
                ErrorOut::new(self.service, &failure).into_response()
            }
        }
    }

    // For a route that says more of its failure than its sentence and code, and so words its own body.
    pub fn log(self, began: Instant, failure: &Failure) {
        let micros = began.elapsed().as_micros();
        failure.log(&self.operation(), Sender::App, micros);
    }
}

// A refusal or failure as the apps parse it: its sentence and its code.
#[derive(Serialize)]
pub struct ErrorOut {
    #[serde(skip)]
    status: StatusCode,
    error: String,
    code: &'static str,
}

impl ErrorOut {
    pub fn new(service: ServiceName, failure: &Failure) -> Self {
        Self {
            status: failure.status(),
            error: failure.sentence(service, Sender::App),
            code: failure.code(),
        }
    }

    pub fn status(&self) -> StatusCode {
        self.status
    }
}

impl IntoResponse for ErrorOut {
    fn into_response(self) -> Response {
        (self.status, Json(self)).into_response()
    }
}

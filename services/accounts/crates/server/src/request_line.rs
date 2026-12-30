use std::sync::Arc;
use std::time::Instant;

use axum::extract::{MatchedPath, Request, State};
use axum::middleware::Next;
use axum::response::Response;
use service_web::failure::{Failure, Sender};

use crate::app::App;

// One line for each request by its route, with its outcome, status and time. No body, token or address is in it.
#[derive(Clone, Copy)]
pub struct RequestLine {
    listener: &'static str,
    sender: Sender,
}

impl RequestLine {
    pub const PUBLIC: Self = Self {
        listener: "rest",
        sender: Sender::App,
    };
    pub const INTERNAL: Self = Self {
        listener: "internal",
        sender: Sender::Service,
    };

    pub async fn log(
        State(line): State<Self>,
        path: MatchedPath,
        request: Request,
        next: Next,
    ) -> Response {
        let began = Instant::now();
        let route = format!("{} {} {}", line.listener, request.method(), path.as_str());
        let operation = App::NAME.operation(&route);
        let response = next.run(request).await;

        let micros = began.elapsed().as_micros();
        match response.extensions().get::<Arc<Failure>>() {
            Some(failure) => failure.log(&operation, line.sender, micros),
            None => {
                let status = response.status().as_u16();
                tracing::info!(operation, outcome = "ok", status, micros);
            }
        }
        response
    }
}

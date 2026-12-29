use std::sync::Arc;
use std::time::Instant;

use axum::extract::{MatchedPath, Request};
use axum::middleware::Next;
use axum::response::Response;
use service_web::failure::{Failure, Sender};

use crate::app::App;

// One line for each request by its route, with its outcome, status and time. No body, token or address is in it.
pub async fn request_line(path: MatchedPath, request: Request, next: Next) -> Response {
    let began = Instant::now();
    let operation = App::NAME.operation(&format!("rest {} {}", request.method(), path.as_str()));
    let response = next.run(request).await;

    let micros = began.elapsed().as_micros();
    match response.extensions().get::<Arc<Failure>>() {
        Some(failure) => failure.log(&operation, Sender::App, micros),
        None => {
            let status = response.status().as_u16();
            tracing::info!(operation, outcome = "ok", status, micros);
        }
    }
    response
}

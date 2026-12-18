use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use sqlx::PgPool;

// Ready while the database answers within `Health::WAIT`, as the container's health check and the edge ask.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Health {
    Ready,
    Unavailable,
}

impl Health {
    pub const WAIT: Duration = Duration::from_secs(1);

    pub fn outcome(self) -> &'static str {
        match self {
            Self::Ready => "ready",
            Self::Unavailable => "unavailable",
        }
    }
}

#[derive(Serialize)]
pub struct HealthOut {
    status: &'static str,
}

impl From<Health> for HealthOut {
    fn from(health: Health) -> Self {
        Self {
            status: health.outcome(),
        }
    }
}

impl IntoResponse for Health {
    fn into_response(self) -> Response {
        let status = match self {
            Self::Ready => StatusCode::OK,
            Self::Unavailable => StatusCode::SERVICE_UNAVAILABLE,
        };

        (status, Json(HealthOut::from(self))).into_response()
    }
}

pub async fn health(State(pool): State<PgPool>) -> Health {
    let began = Instant::now();
    let operation = "roadmap.internal.health";

    let answered = tokio::time::timeout(Health::WAIT, sqlx::query("select 1").execute(&pool)).await;

    let micros = began.elapsed().as_micros();
    match answered {
        Ok(Ok(_)) => {
            tracing::info!(operation, outcome = Health::Ready.outcome(), micros);
            Health::Ready
        }
        Ok(Err(error)) => {
            let outcome = Health::Unavailable.outcome();
            tracing::warn!(operation, outcome, micros, %error, "the database failed the health check");
            Health::Unavailable
        }
        Err(_) => {
            let outcome = Health::Unavailable.outcome();
            let wait = Health::WAIT.as_millis();
            tracing::warn!(
                operation,
                outcome,
                micros,
                "the database did not answer within {wait} ms"
            );
            Health::Unavailable
        }
    }
}

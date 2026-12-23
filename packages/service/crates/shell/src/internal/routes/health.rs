use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use sqlx::PgPool;

use crate::internal::doors::InternalDoor;
use crate::product::Product;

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

// `GET /health`: whether the database, which the service cannot answer without, answers it.
pub struct HealthCheck {
    product: Product,
    pool: PgPool,
}

impl HealthCheck {
    pub fn new(product: Product, pool: PgPool) -> Self {
        Self { product, pool }
    }

    pub async fn get(State(check): State<Arc<Self>>) -> Health {
        let began = Instant::now();
        let operation = InternalDoor::new(check.product, "health").operation();

        let asked = sqlx::query("select 1").execute(&check.pool);
        let answered = tokio::time::timeout(Health::WAIT, asked).await;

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
}

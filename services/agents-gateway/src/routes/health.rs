use axum::Json;
use axum::Router;
use axum::routing::get;
use serde_json::{Value, json};

// Answers while the process serves. It asks no service: one that is down would take the gateway, and with it the others, out.
pub struct Health;

impl Health {
    pub const PATH: &str = "/health";

    pub fn router() -> Router {
        Router::new().route(Self::PATH, get(Self::get))
    }

    pub async fn get() -> Json<Value> {
        Json(json!({"status": "ready"}))
    }
}

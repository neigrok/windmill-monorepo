use axum::Json;

use crate::internal::schemas::HealthOut;

pub async fn health() -> Json<HealthOut> {
    Json(HealthOut { status: "serving" })
}

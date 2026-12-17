pub mod health;

use axum::Router;
use axum::routing::get;
use sqlx::PgPool;

// The doors of the internal listener, which only the services beside this one reach.
pub fn router(pool: PgPool) -> Router {
    Router::new().route("/health", get(health::health)).with_state(pool)
}

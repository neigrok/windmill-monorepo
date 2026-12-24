pub mod answer_echoes;

use std::sync::Arc;

use actions::answer_echoes::AnswerEchoes;
use axum::Router;
use axum::routing::put;
use storage::echo_tables::PgEchoTables;
use sync_postgres::store::PgStore;

// The door for a person's answer about Echoes, which the host puts behind the internal secret beside those every product has.
pub fn router(answer: AnswerEchoes<PgStore, PgEchoTables>) -> Router {
    Router::new()
        .route(
            "/internal/accounts/{id}/echoes",
            put(answer_echoes::answer_echoes),
        )
        .with_state(Arc::new(answer))
}

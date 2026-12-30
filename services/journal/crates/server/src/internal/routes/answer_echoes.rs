use std::sync::Arc;
use std::time::Instant;

use actions::answer_echoes::AnswerEchoes;
use axum::body::Bytes;
use axum::extract::rejection::BytesRejection;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use echoes::echo_account::EchoesAnswer;
use echoes::ids::AccountId;
use product_journal::clock::EpochMillis;
use serde::Deserialize;
use service_shell::errors::InternalError;
use service_shell::internal::doors::InternalDoor;
use storage::echo_tables::PgEchoTables;
use sync_core::id::AccountId as SyncAccountId;
use sync_postgres::store::PgStore;

use crate::errors::AnswerError;
use crate::product::JOURNAL;

// What the person answered, and when, in milliseconds since the epoch.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EchoesAnswerIn {
    on: bool,
    answered_at: u64,
}

impl EchoesAnswerIn {
    // The greatest whole number JSON carries to every reader unchanged.
    pub const LATEST: u64 = (1 << 53) - 1;

    pub fn answer(&self) -> Result<EchoesAnswer, AnswerError> {
        if !(1..=Self::LATEST).contains(&self.answered_at) {
            return Err(AnswerError::AnsweredAt(self.answered_at));
        }

        Ok(EchoesAnswer::new(
            self.on,
            EpochMillis::new(self.answered_at),
        ))
    }
}

// `PUT /internal/accounts/{id}/echoes`: the answer kept unless a later one is, `204` either way.
pub async fn answer_echoes(
    State(answer): State<Arc<AnswerEchoes<PgStore, PgEchoTables>>>,
    Path(id): Path<String>,
    body: Result<Bytes, BytesRejection>,
) -> Response {
    let began = Instant::now();

    let answered: Result<Response, AnswerError> = async {
        let account = SyncAccountId::new(&id).map_err(InternalError::AccountId)?;
        let sent: EchoesAnswerIn = serde_json::from_slice(&body?).map_err(InternalError::Body)?;

        answer.run(&AccountId::new(account.as_str()), sent.answer()?).await?;

        Ok(StatusCode::NO_CONTENT.into_response())
    }
    .await;

    InternalDoor::new(JOURNAL, "answer_echoes").answer(began, answered)
}

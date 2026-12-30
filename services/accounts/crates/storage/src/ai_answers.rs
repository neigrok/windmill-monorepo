use domain::account::AccountId;
use domain::ai_answer::{AiAnswer, AiAnswers, AiFeature, GivenAnswer, StandingAnswer};
use domain::clock::EpochMillis;
use domain::version::Version;
use sqlx::postgres::{PgConnection, PgPool};

use crate::errors::{SaveError, StoreFault};

// What each account answered about the AI services, a row for each feature it was asked about.
#[derive(Clone)]
pub struct AiAnswerRepository {
    pool: PgPool,
}

impl AiAnswerRepository {
    const TABLE: &str = "ai_consent";

    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn find_by_account(&self, account: AccountId) -> Result<AiAnswers, StoreFault> {
        let rows: Vec<(String, String, i64, i64)> = sqlx::query_as(
            "select feature, answer, answered_at_ms, version from ai_consent where user_id = $1",
        )
        .bind(account.uuid())
        .fetch_all(&self.pool)
        .await?;

        let standing = rows.into_iter().map(|(feature, answer, answered_at, version)| {
            let feature = AiFeature::parse(&feature).ok_or(StoreFault::Unread {
                column: "ai_consent.feature",
            })?;
            let answer = AiAnswer::parse(&answer).ok_or(StoreFault::Unread {
                column: "ai_consent.answer",
            })?;
            let given = GivenAnswer {
                feature,
                answer,
                at: EpochMillis::new(answered_at),
            };
            Ok(StandingAnswer::stored(
                account,
                given,
                Version::new(version),
            ))
        });
        Ok(AiAnswers::new(
            account,
            standing.collect::<Result<_, StoreFault>>()?,
        ))
    }

    pub async fn save(
        connection: &mut PgConnection,
        answer: &StandingAnswer,
        now: EpochMillis,
    ) -> Result<(), SaveError> {
        let statement = if answer.version().is_new() {
            "insert into ai_consent (user_id, feature, answer, answered_at_ms, stored_at_ms, version)
             values ($1, $2, $3, $4, $5, $6 + 1)"
        } else {
            "update ai_consent set answer = $3, answered_at_ms = $4, stored_at_ms = $5, version = version + 1
             where user_id = $1 and feature = $2 and version = $6"
        };

        let written = sqlx::query(statement)
            .bind(answer.account().uuid())
            .bind(answer.feature().name())
            .bind(answer.answer().name())
            .bind(answer.answered_at().get())
            .bind(now.get())
            .bind(answer.version().get())
            .execute(connection)
            .await
            .map_err(|error| SaveError::new(Self::TABLE, error))?;

        SaveError::unless_one(Self::TABLE, written.rows_affected())
    }
}

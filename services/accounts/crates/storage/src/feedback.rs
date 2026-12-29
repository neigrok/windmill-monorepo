use domain::account::{Account, AccountId};
use domain::clock::EpochMillis;
use domain::feedback::Feedback;
use domain::telemetry::SessionKey;
use sqlx::postgres::{PgConnection, PgPool};

use crate::errors::{SaveError, StoreFault};

// What people wrote to us.
#[derive(Clone)]
pub struct FeedbackRepository {
    pool: PgPool,
}

impl FeedbackRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn drop_older(&self, than: EpochMillis, most: i64) -> Result<u64, StoreFault> {
        let dropped = sqlx::query(
            "delete from feedback where id in (
                 select id from feedback where ts < to_timestamp($1::bigint / 1000.0) order by id limit $2)",
        )
        .bind(than.get())
        .bind(most)
        .execute(&self.pool)
        .await?;

        Ok(dropped.rows_affected())
    }

    pub async fn insert(
        connection: &mut PgConnection,
        feedback: &Feedback,
    ) -> Result<(), SaveError> {
        sqlx::query(
            "insert into feedback (session_key, user_id, message, email, context) values ($1, $2, $3, $4, $5)",
        )
        .bind(feedback.session().map(SessionKey::as_str))
        .bind(feedback.account().map(AccountId::uuid))
        .bind(feedback.message())
        .bind(feedback.email())
        .bind(feedback.context())
        .execute(connection)
        .await?;

        Ok(())
    }

    // What was said signed out is theirs by the address typed into it. An open account's own stays, whatever address it typed.
    pub async fn forget(connection: &mut PgConnection, account: &Account) -> Result<(), SaveError> {
        sqlx::query(
            "delete from feedback where user_id = $1 or (user_id is null and lower(email) = lower($2))",
        )
        .bind(account.id().uuid())
        .bind(account.email().as_str())
        .execute(connection)
        .await?;

        Ok(())
    }
}

use domain::account::AccountId;
use domain::clock::EpochMillis;
use domain::debt::Debt;
use domain::owed_unbind::OwedUnbind;
use domain::version::Version;
use sqlx::postgres::{PgConnection, PgPool};
use uuid::Uuid;

use crate::errors::{SaveError, StoreFault};

// The erased accounts whose subscriptions are still to be unbound. A trigger owes one whenever an account's row goes.
#[derive(Clone)]
pub struct OwedUnbindRepository {
    pool: PgPool,
}

impl OwedUnbindRepository {
    const TABLE: &str = "owed_subscription_unbinds";

    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn find(&self, account: AccountId) -> Result<Option<OwedUnbind>, StoreFault> {
        let row: Option<OwedUnbindRow> = sqlx::query_as(
            "select account_id, owed_since_ms, attempts, next_attempt_ms, reported_at_ms, version
             from owed_subscription_unbinds where account_id = $1",
        )
        .bind(account.uuid())
        .fetch_optional(&self.pool)
        .await?;

        Ok(row.map(OwedUnbind::from))
    }

    // The longest owed first.
    pub async fn find_due(
        &self,
        now: EpochMillis,
        most: i64,
    ) -> Result<Vec<OwedUnbind>, StoreFault> {
        let rows: Vec<OwedUnbindRow> = sqlx::query_as(
            "select account_id, owed_since_ms, attempts, next_attempt_ms, reported_at_ms, version
             from owed_subscription_unbinds where next_attempt_ms is null or next_attempt_ms <= $1
             order by owed_since_ms, account_id limit $2",
        )
        .bind(now.get())
        .bind(most)
        .fetch_all(&self.pool)
        .await?;

        Ok(rows.into_iter().map(OwedUnbind::from).collect())
    }

    pub async fn save(connection: &mut PgConnection, unbind: &OwedUnbind) -> Result<(), SaveError> {
        let written = sqlx::query(
            "update owed_subscription_unbinds
             set attempts = $3, next_attempt_ms = $4, reported_at_ms = $5, version = version + 1
             where account_id = $1 and version = $2",
        )
        .bind(unbind.account().uuid())
        .bind(unbind.version().get())
        .bind(unbind.debt().attempts())
        .bind(unbind.debt().next_at().map(EpochMillis::get))
        .bind(unbind.debt().reported_at().map(EpochMillis::get))
        .execute(connection)
        .await?;

        SaveError::unless_one(Self::TABLE, written.rows_affected())
    }

    pub async fn remove(
        connection: &mut PgConnection,
        unbind: &OwedUnbind,
    ) -> Result<(), SaveError> {
        let removed = sqlx::query(
            "delete from owed_subscription_unbinds where account_id = $1 and version = $2",
        )
        .bind(unbind.account().uuid())
        .bind(unbind.version().get())
        .execute(connection)
        .await?;

        SaveError::unless_one(Self::TABLE, removed.rows_affected())
    }
}

#[derive(sqlx::FromRow)]
struct OwedUnbindRow {
    account_id: Uuid,
    owed_since_ms: i64,
    attempts: i32,
    next_attempt_ms: Option<i64>,
    reported_at_ms: Option<i64>,
    version: i64,
}

impl From<OwedUnbindRow> for OwedUnbind {
    fn from(row: OwedUnbindRow) -> Self {
        let debt = Debt::stored(
            EpochMillis::new(row.owed_since_ms),
            row.attempts,
            row.next_attempt_ms.map(EpochMillis::new),
            row.reported_at_ms.map(EpochMillis::new),
        );
        OwedUnbind::stored(
            AccountId::new(row.account_id),
            debt,
            Version::new(row.version),
        )
    }
}

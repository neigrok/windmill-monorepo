use domain::ledger::LedgerCursor;
use domain::version::Version;
use sqlx::postgres::{PgConnection, PgPool};

use crate::errors::{SaveError, StoreFault};

// How far the copy of the subscriptions' ledger has read. The schema seeds its one row.
#[derive(Clone)]
pub struct LedgerCursorRepository {
    pool: PgPool,
}

impl LedgerCursorRepository {
    const TABLE: &str = "subscription_feed_cursor";

    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn find(&self) -> Result<LedgerCursor, StoreFault> {
        let (epoch, seq, version): (Option<String>, i64, i64) =
            sqlx::query_as("select epoch, seq, version from subscription_feed_cursor")
                .fetch_one(&self.pool)
                .await?;

        Ok(LedgerCursor::stored(epoch, seq, Version::new(version)))
    }

    pub async fn save(
        connection: &mut PgConnection,
        cursor: &LedgerCursor,
    ) -> Result<(), SaveError> {
        let written = sqlx::query(
            "update subscription_feed_cursor set epoch = $1, seq = $2, version = version + 1 where version = $3",
        )
        .bind(cursor.epoch())
        .bind(cursor.seq())
        .bind(cursor.version().get())
        .execute(connection)
        .await?;

        SaveError::unless_one(Self::TABLE, written.rows_affected())
    }
}

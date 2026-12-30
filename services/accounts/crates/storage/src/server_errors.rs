use domain::account::Account;
use domain::clock::EpochMillis;
use sqlx::postgres::{PgConnection, PgPool};

use crate::errors::{SaveError, StoreFault};

// The failures people met here.
#[derive(Clone)]
pub struct ServerErrorRepository {
    pool: PgPool,
}

impl ServerErrorRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn drop_older(&self, than: EpochMillis, most: i64) -> Result<u64, StoreFault> {
        let dropped = sqlx::query(
            "delete from server_errors where id in (
                 select id from server_errors where ts < to_timestamp($1::bigint / 1000.0) order by id limit $2)",
        )
        .bind(than.get())
        .bind(most)
        .execute(&self.pool)
        .await?;

        Ok(dropped.rows_affected())
    }

    pub async fn forget(connection: &mut PgConnection, account: &Account) -> Result<(), SaveError> {
        sqlx::query("delete from server_errors where actor = $1")
            .bind(account.id().uuid())
            .execute(connection)
            .await?;

        Ok(())
    }
}

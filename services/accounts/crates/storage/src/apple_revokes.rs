use domain::apple_revoke::AppleRevoke;
use domain::clock::EpochMillis;
use domain::debt::Debt;
use domain::version::Version;
use sqlx::postgres::{PgConnection, PgPool};

use crate::apple_token::AppleTokenColumns;
use crate::errors::{SaveError, StoreFault};

// What Apple is still to forget. A trigger owes one whenever a door of Apple's goes, whatever took it.
#[derive(Clone)]
pub struct AppleRevokeRepository {
    pool: PgPool,
}

impl AppleRevokeRepository {
    const TABLE: &str = "owed_apple_revokes";

    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn find(&self, id: i64) -> Result<Option<AppleRevoke>, StoreFault> {
        let row: Option<AppleRevokeRow> = sqlx::query_as(
            "select id, seal_key, refresh_token_sealed, token_client, owed_since_ms, attempts, next_attempt_ms, reported_at_ms,
                    version
             from owed_apple_revokes where id = $1",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;

        row.map(AppleRevoke::try_from).transpose()
    }

    // The longest owed first.
    pub async fn find_due(
        &self,
        now: EpochMillis,
        most: i64,
    ) -> Result<Vec<AppleRevoke>, StoreFault> {
        let rows: Vec<AppleRevokeRow> = sqlx::query_as(
            "select id, seal_key, refresh_token_sealed, token_client, owed_since_ms, attempts, next_attempt_ms, reported_at_ms,
                    version
             from owed_apple_revokes where next_attempt_ms is null or next_attempt_ms <= $1
             order by owed_since_ms, id limit $2",
        )
        .bind(now.get())
        .bind(most)
        .fetch_all(&self.pool)
        .await?;

        rows.into_iter().map(AppleRevoke::try_from).collect()
    }

    pub async fn drop_older(&self, than: EpochMillis, most: i64) -> Result<u64, StoreFault> {
        let dropped = sqlx::query(
            "delete from owed_apple_revokes where id in (
                 select id from owed_apple_revokes where owed_since_ms <= $1 order by id limit $2)",
        )
        .bind(than.get())
        .bind(most)
        .execute(&self.pool)
        .await?;

        Ok(dropped.rows_affected())
    }

    pub async fn save(
        connection: &mut PgConnection,
        revoke: &AppleRevoke,
    ) -> Result<(), SaveError> {
        let written = sqlx::query(
            "update owed_apple_revokes set attempts = $3, next_attempt_ms = $4, reported_at_ms = $5, version = version + 1
             where id = $1 and version = $2",
        )
        .bind(revoke.id())
        .bind(revoke.version().get())
        .bind(revoke.debt().attempts())
        .bind(revoke.debt().next_at().map(EpochMillis::get))
        .bind(revoke.debt().reported_at().map(EpochMillis::get))
        .execute(connection)
        .await?;

        SaveError::unless_one(Self::TABLE, written.rows_affected())
    }

    pub async fn remove(
        connection: &mut PgConnection,
        revoke: &AppleRevoke,
    ) -> Result<(), SaveError> {
        let removed = sqlx::query("delete from owed_apple_revokes where id = $1 and version = $2")
            .bind(revoke.id())
            .bind(revoke.version().get())
            .execute(connection)
            .await?;

        SaveError::unless_one(Self::TABLE, removed.rows_affected())
    }
}

#[derive(sqlx::FromRow)]
struct AppleRevokeRow {
    id: i64,
    #[sqlx(flatten)]
    token: AppleTokenColumns,
    owed_since_ms: i64,
    attempts: i32,
    next_attempt_ms: Option<i64>,
    reported_at_ms: Option<i64>,
    version: i64,
}

impl TryFrom<AppleRevokeRow> for AppleRevoke {
    type Error = StoreFault;

    fn try_from(row: AppleRevokeRow) -> Result<Self, StoreFault> {
        let token = row.token.token()?.ok_or(StoreFault::Unread {
            column: "owed_apple_revokes.refresh_token_sealed",
        })?;
        let debt = Debt::stored(
            EpochMillis::new(row.owed_since_ms),
            row.attempts,
            row.next_attempt_ms.map(EpochMillis::new),
            row.reported_at_ms.map(EpochMillis::new),
        );
        Ok(AppleRevoke::stored(
            row.id,
            token,
            debt,
            Version::new(row.version),
        ))
    }
}

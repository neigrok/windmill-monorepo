use domain::clock::EpochMillis;
use domain::installation::NetworkCount;
use domain::secrets::Digest;
use domain::version::Version;
use sqlx::postgres::{PgConnection, PgPool};

use crate::errors::{SaveError, StoreFault};

// What each network has used of its allowance, in the window its digest names.
#[derive(Clone)]
pub struct NetworkCountRepository {
    pool: PgPool,
}

impl NetworkCountRepository {
    const TABLE: &str = "ai_installation_network_limits";

    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn find(&self, network: &Digest) -> Result<Option<NetworkCount>, StoreFault> {
        let row: Option<(i64, i32, i64)> = sqlx::query_as(
            "select expires_at_ms, count, version from ai_installation_network_limits where network_digest = $1",
        )
        .bind(network.as_str())
        .fetch_optional(&self.pool)
        .await?;

        Ok(row.map(|(ends_at, used, version)| {
            NetworkCount::stored(
                network.clone(),
                EpochMillis::new(ends_at),
                used,
                Version::new(version),
            )
        }))
    }

    pub async fn drop_expired(&self, now: EpochMillis, most: i64) -> Result<u64, StoreFault> {
        let dropped = sqlx::query(
            "delete from ai_installation_network_limits where network_digest in (
                 select network_digest from ai_installation_network_limits where expires_at_ms <= $1 limit $2)",
        )
        .bind(now.get())
        .bind(most)
        .execute(&self.pool)
        .await?;

        Ok(dropped.rows_affected())
    }

    pub async fn save(
        connection: &mut PgConnection,
        count: &NetworkCount,
    ) -> Result<(), SaveError> {
        let statement = if count.version().is_new() {
            "insert into ai_installation_network_limits (network_digest, expires_at_ms, count, version)
             values ($1, $2, $3, $4 + 1)"
        } else {
            "update ai_installation_network_limits set expires_at_ms = $2, count = $3, version = version + 1
             where network_digest = $1 and version = $4"
        };
        let written = sqlx::query(statement)
            .bind(count.network().as_str())
            .bind(count.ends_at().get())
            .bind(count.used())
            .bind(count.version().get())
            .execute(connection)
            .await
            .map_err(|error| SaveError::new(Self::TABLE, error))?;

        SaveError::unless_one(Self::TABLE, written.rows_affected())
    }
}

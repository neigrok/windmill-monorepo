use domain::clock::EpochMillis;
use domain::google_nonce::GoogleNonce;
use domain::secrets::Digest;
use sqlx::postgres::{PgConnection, PgPool};

use crate::errors::{SaveError, StoreFault};

// The nonces no sign-in has brought back. One is written once and then deleted, so it carries no version.
#[derive(Clone)]
pub struct GoogleNonceRepository {
    pool: PgPool,
}

impl GoogleNonceRepository {
    const TABLE: &str = "google_nonces";

    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn find(&self, digest: &Digest) -> Result<Option<GoogleNonce>, StoreFault> {
        let expires_ms: Option<i64> =
            sqlx::query_scalar("select expires_ms from google_nonces where nonce_hash = $1")
                .bind(digest.as_str())
                .fetch_optional(&self.pool)
                .await?;

        let expires_at = expires_ms.map(EpochMillis::new);
        Ok(expires_at.map(|expires_at| GoogleNonce::stored(digest.clone(), expires_at)))
    }

    pub async fn drop_expired(&self, now: EpochMillis, most: i64) -> Result<u64, StoreFault> {
        let dropped = sqlx::query(
            "delete from google_nonces where nonce_hash in (select nonce_hash from google_nonces where expires_ms <= $1 limit $2)",
        )
        .bind(now.get())
        .bind(most)
        .execute(&self.pool)
        .await?;

        Ok(dropped.rows_affected())
    }

    pub async fn insert(
        connection: &mut PgConnection,
        nonce: &GoogleNonce,
    ) -> Result<(), SaveError> {
        sqlx::query("insert into google_nonces (nonce_hash, expires_ms) values ($1, $2)")
            .bind(nonce.digest().as_str())
            .bind(nonce.expires_at().get())
            .execute(connection)
            .await
            .map_err(|error| SaveError::new(Self::TABLE, error))?;

        Ok(())
    }

    pub async fn spend(
        connection: &mut PgConnection,
        nonce: &GoogleNonce,
    ) -> Result<(), SaveError> {
        let spent = sqlx::query("delete from google_nonces where nonce_hash = $1")
            .bind(nonce.digest().as_str())
            .execute(connection)
            .await?;

        SaveError::unless_one(Self::TABLE, spent.rows_affected())
    }
}

use domain::challenge::{Challenge, Signer};
use domain::clock::EpochMillis;
use domain::secrets::Digest;
use sqlx::postgres::{PgConnection, PgPool};

use crate::errors::{SaveError, StoreFault};

// The challenges nobody has brought back. One is written once and then deleted, so it carries no version.
#[derive(Clone)]
pub struct ChallengeRepository {
    pool: PgPool,
}

impl ChallengeRepository {
    const TABLE: &str = "challenges";

    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn find(
        &self,
        digest: &Digest,
        signer: Signer,
    ) -> Result<Option<Challenge>, StoreFault> {
        let expires_ms: Option<i64> = sqlx::query_scalar(
            "select expires_ms from challenges where challenge_hash = $1 and signer = $2",
        )
        .bind(digest.as_str())
        .bind(signer.name())
        .fetch_optional(&self.pool)
        .await?;

        let expires_at = expires_ms.map(EpochMillis::new);
        Ok(expires_at.map(|expires_at| Challenge::stored(digest.clone(), signer, expires_at)))
    }

    pub async fn drop_expired(&self, now: EpochMillis, most: i64) -> Result<u64, StoreFault> {
        let dropped = sqlx::query(
            "delete from challenges where challenge_hash in (select challenge_hash from challenges where expires_ms <= $1 limit $2)",
        )
        .bind(now.get())
        .bind(most)
        .execute(&self.pool)
        .await?;

        Ok(dropped.rows_affected())
    }

    pub async fn insert(
        connection: &mut PgConnection,
        challenge: &Challenge,
    ) -> Result<(), SaveError> {
        sqlx::query(
            "insert into challenges (challenge_hash, signer, expires_ms) values ($1, $2, $3)",
        )
        .bind(challenge.digest().as_str())
        .bind(challenge.signer().name())
        .bind(challenge.expires_at().get())
        .execute(connection)
        .await
        .map_err(|error| SaveError::new(Self::TABLE, error))?;

        Ok(())
    }

    pub async fn spend(
        connection: &mut PgConnection,
        challenge: &Challenge,
    ) -> Result<(), SaveError> {
        let spent = sqlx::query("delete from challenges where challenge_hash = $1")
            .bind(challenge.digest().as_str())
            .execute(connection)
            .await?;

        SaveError::unless_one(Self::TABLE, spent.rows_affected())
    }
}

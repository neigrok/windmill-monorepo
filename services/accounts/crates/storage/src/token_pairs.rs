use domain::account::AccountId;
use domain::agent_client::ClientId;
use domain::clock::EpochMillis;
use domain::connection::TokenPair;
use domain::secrets::Digest;
use domain::tool_scope::ToolScope;
use domain::version::Version;
use sqlx::postgres::{PgConnection, PgPool};
use uuid::Uuid;

use crate::errors::{SaveError, StoreFault};

#[derive(Clone)]
pub struct TokenPairRepository {
    pool: PgPool,
}

impl TokenPairRepository {
    const TABLE: &str = "oauth_tokens";

    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn find_by_access(&self, access: &Digest) -> Result<Option<TokenPair>, StoreFault> {
        let row: Option<TokenPairRow> = sqlx::query_as(
            "select token_hash, refresh_hash, client_id, user_id, resource, scope, expires_ms, refresh_expires_ms,
                    rotated_ms, version
             from oauth_tokens
             where token_hash = $1 and refresh_hash is not null and refresh_expires_ms is not null",
        )
        .bind(access.as_str())
        .fetch_optional(&self.pool)
        .await?;

        Ok(row.map(TokenPair::from))
    }

    pub async fn find_by_refresh(&self, refresh: &Digest) -> Result<Option<TokenPair>, StoreFault> {
        let row: Option<TokenPairRow> = sqlx::query_as(
            "select token_hash, refresh_hash, client_id, user_id, resource, scope, expires_ms, refresh_expires_ms,
                    rotated_ms, version
             from oauth_tokens where refresh_hash = $1 and refresh_expires_ms is not null",
        )
        .bind(refresh.as_str())
        .fetch_optional(&self.pool)
        .await?;

        Ok(row.map(TokenPair::from))
    }

    pub async fn find_unspent(&self, account: AccountId) -> Result<Vec<TokenPair>, StoreFault> {
        let rows: Vec<TokenPairRow> = sqlx::query_as(
            "select token_hash, refresh_hash, client_id, user_id, resource, scope, expires_ms, refresh_expires_ms,
                    rotated_ms, version
             from oauth_tokens
             where user_id = $1 and rotated_ms is null and refresh_hash is not null and refresh_expires_ms is not null",
        )
        .bind(account.uuid())
        .fetch_all(&self.pool)
        .await?;

        Ok(rows.into_iter().map(TokenPair::from).collect())
    }

    // A pair is over with its refresh token, and a spent one after a while. The oldest rows have no refresh token.
    pub async fn drop_expired(
        &self,
        now: EpochMillis,
        spent_before: EpochMillis,
        most: i64,
    ) -> Result<u64, StoreFault> {
        let dropped = sqlx::query(
            "delete from oauth_tokens where token_hash in (
                 select token_hash from oauth_tokens
                 where coalesce(refresh_expires_ms, expires_ms) <= $1 or rotated_ms <= $2 limit $3)",
        )
        .bind(now.get())
        .bind(spent_before.get())
        .bind(most)
        .execute(&self.pool)
        .await?;

        Ok(dropped.rows_affected())
    }

    // A rollback's server refuses a token whose account was closed since, by its generation.
    pub async fn save(connection: &mut PgConnection, pair: &TokenPair) -> Result<(), SaveError> {
        let statement = if pair.version().is_new() {
            "insert into oauth_tokens (token_hash, refresh_hash, client_id, user_id, resource, scope, expires_ms,
                                       refresh_expires_ms, rotated_ms, version, account_generation)
             values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10 + 1, (select oauth_generation from users where id = $4))"
        } else {
            "update oauth_tokens set refresh_hash = $2, client_id = $3, user_id = $4, resource = $5, scope = $6,
                    expires_ms = $7, refresh_expires_ms = $8, rotated_ms = $9, version = version + 1
             where token_hash = $1 and version = $10"
        };

        let written = sqlx::query(statement)
            .bind(pair.access().as_str())
            .bind(pair.refresh().as_str())
            .bind(pair.client().as_str())
            .bind(pair.account().uuid())
            .bind(pair.resource())
            .bind(pair.scope().text())
            .bind(pair.access_expires_at().get())
            .bind(pair.refresh_expires_at().get())
            .bind(pair.spent_at().map(EpochMillis::get))
            .bind(pair.version().get())
            .execute(connection)
            .await
            .map_err(|error| SaveError::new(Self::TABLE, error))?;

        SaveError::unless_one(Self::TABLE, written.rows_affected())
    }

    // All a client holds of an account, however many that is.
    pub async fn forget(
        connection: &mut PgConnection,
        account: AccountId,
        client: &ClientId,
    ) -> Result<(), SaveError> {
        sqlx::query("delete from oauth_tokens where user_id = $1 and client_id = $2")
            .bind(account.uuid())
            .bind(client.as_str())
            .execute(connection)
            .await?;

        Ok(())
    }
}

#[derive(sqlx::FromRow)]
struct TokenPairRow {
    token_hash: String,
    refresh_hash: String,
    client_id: String,
    user_id: Uuid,
    resource: String,
    scope: String,
    expires_ms: i64,
    refresh_expires_ms: i64,
    rotated_ms: Option<i64>,
    version: i64,
}

impl From<TokenPairRow> for TokenPair {
    fn from(row: TokenPairRow) -> Self {
        TokenPair::stored(
            Digest::stored(row.token_hash),
            Digest::stored(row.refresh_hash),
            ClientId::stored(row.client_id),
            AccountId::new(row.user_id),
            row.resource,
            ToolScope::stored(&row.scope),
            EpochMillis::new(row.expires_ms),
            EpochMillis::new(row.refresh_expires_ms),
            row.rotated_ms.map(EpochMillis::new),
            Version::new(row.version),
        )
    }
}

use domain::account::AccountId;
use domain::agent_key::{AgentKey, AgentKeyId, KeyName};
use domain::clock::EpochMillis;
use domain::secrets::Digest;
use domain::tool_scope::ToolScope;
use domain::version::Version;
use sqlx::postgres::{PgConnection, PgPool};
use uuid::Uuid;

use crate::errors::{SaveError, StoreFault};

// The keys that stand. An ended one is only marked, until each product service has heard of its end.
#[derive(Clone)]
pub struct AgentKeyRepository {
    pool: PgPool,
}

impl AgentKeyRepository {
    const TABLE: &str = "mcp_keys";

    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn find(&self, id: AgentKeyId) -> Result<Option<AgentKey>, StoreFault> {
        let row: Option<AgentKeyRow> = sqlx::query_as(
            "select id, token_hash, user_id, name, scope, created_ms, last_used_ms, expires_ms, version
             from mcp_keys where id = $1 and revoked_ms is null",
        )
        .bind(id.uuid())
        .fetch_optional(&self.pool)
        .await?;

        Ok(row.map(AgentKey::from))
    }

    pub async fn find_by_digest(&self, digest: &Digest) -> Result<Option<AgentKey>, StoreFault> {
        let row: Option<AgentKeyRow> = sqlx::query_as(
            "select id, token_hash, user_id, name, scope, created_ms, last_used_ms, expires_ms, version
             from mcp_keys where token_hash = $1 and revoked_ms is null",
        )
        .bind(digest.as_str())
        .fetch_optional(&self.pool)
        .await?;

        Ok(row.map(AgentKey::from))
    }

    // The newest comes first.
    pub async fn find_by_account(&self, account: AccountId) -> Result<Vec<AgentKey>, StoreFault> {
        let rows: Vec<AgentKeyRow> = sqlx::query_as(
            "select id, token_hash, user_id, name, scope, created_ms, last_used_ms, expires_ms, version
             from mcp_keys where user_id = $1 and revoked_ms is null order by created_ms desc, id",
        )
        .bind(account.uuid())
        .fetch_all(&self.pool)
        .await?;

        Ok(rows.into_iter().map(AgentKey::from).collect())
    }

    pub async fn save(connection: &mut PgConnection, key: &AgentKey) -> Result<(), SaveError> {
        let statement = if key.version().is_new() {
            "insert into mcp_keys (id, token_hash, user_id, name, scope, created_ms, last_used_ms, expires_ms, version)
             values ($1, $2, $3, $4, $5, $6, $7, $8, $9 + 1)"
        } else {
            "update mcp_keys set token_hash = $2, user_id = $3, name = $4, scope = $5, created_ms = $6,
                    last_used_ms = $7, expires_ms = $8, version = version + 1
             where id = $1 and version = $9 and revoked_ms is null"
        };

        let written = sqlx::query(statement)
            .bind(key.id().uuid())
            .bind(key.digest().as_str())
            .bind(key.account().uuid())
            .bind(key.name().as_str())
            .bind(key.scope().text())
            .bind(key.created_at().get())
            .bind(key.last_used_at().map(EpochMillis::get))
            .bind(key.expires_at().map(EpochMillis::get))
            .bind(key.version().get())
            .execute(connection)
            .await
            .map_err(|error| SaveError::new(Self::TABLE, error))?;

        SaveError::unless_one(Self::TABLE, written.rows_affected())
    }

    pub async fn end(
        connection: &mut PgConnection,
        key: &AgentKey,
        now: EpochMillis,
    ) -> Result<(), SaveError> {
        let written = sqlx::query(
            "update mcp_keys set revoked_ms = $3, version = version + 1
             where id = $1 and version = $2 and revoked_ms is null",
        )
        .bind(key.id().uuid())
        .bind(key.version().get())
        .bind(now.get())
        .execute(connection)
        .await?;

        SaveError::unless_one(Self::TABLE, written.rows_affected())
    }

    // One of another kind is not found here, and that is no fault.
    pub async fn drop_ended(connection: &mut PgConnection, id: &str) -> Result<(), SaveError> {
        sqlx::query("delete from mcp_keys where id::text = $1 and revoked_ms is not null")
            .bind(id)
            .execute(connection)
            .await?;

        Ok(())
    }
}

#[derive(sqlx::FromRow)]
struct AgentKeyRow {
    id: Uuid,
    token_hash: String,
    user_id: Uuid,
    name: String,
    scope: String,
    created_ms: i64,
    last_used_ms: Option<i64>,
    expires_ms: Option<i64>,
    version: i64,
}

impl From<AgentKeyRow> for AgentKey {
    fn from(row: AgentKeyRow) -> Self {
        AgentKey::stored(
            AgentKeyId::new(row.id),
            Digest::stored(row.token_hash),
            AccountId::new(row.user_id),
            KeyName::stored(row.name),
            ToolScope::stored(&row.scope),
            EpochMillis::new(row.created_ms),
            row.last_used_ms.map(EpochMillis::new),
            row.expires_ms.map(EpochMillis::new),
            Version::new(row.version),
        )
    }
}

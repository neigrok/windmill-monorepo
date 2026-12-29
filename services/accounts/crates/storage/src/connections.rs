use domain::account::AccountId;
use domain::agent_client::ClientId;
use domain::clock::EpochMillis;
use domain::connection::{Connection, ConnectionId};
use domain::tool_scope::ToolScope;
use domain::version::Version;
use sqlx::postgres::{PgConnection, PgPool};
use uuid::Uuid;

use crate::errors::{SaveError, StoreFault};

// One row for an account and a client. An ended one is only marked, until each product service has heard of its end.
#[derive(Clone)]
pub struct ConnectionRepository {
    pool: PgPool,
}

impl ConnectionRepository {
    const TABLE: &str = "oauth_grants";

    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    // An ended one too, since a new one takes its row.
    pub async fn find(
        &self,
        account: AccountId,
        client: &ClientId,
    ) -> Result<Option<Connection>, StoreFault> {
        let row: Option<ConnectionRow> = sqlx::query_as(
            "select id, user_id, client_id, scope, granted_ms, last_used_ms, revoked_ms, version
             from oauth_grants where user_id = $1 and client_id = $2",
        )
        .bind(account.uuid())
        .bind(client.as_str())
        .fetch_optional(&self.pool)
        .await?;

        Ok(row.map(Connection::from))
    }

    // Those that stand, the one used last first.
    pub async fn find_by_account(&self, account: AccountId) -> Result<Vec<Connection>, StoreFault> {
        let rows: Vec<ConnectionRow> = sqlx::query_as(
            "select id, user_id, client_id, scope, granted_ms, last_used_ms, revoked_ms, version
             from oauth_grants where user_id = $1 and revoked_ms is null
             order by last_used_ms desc, granted_ms desc, client_id",
        )
        .bind(account.uuid())
        .fetch_all(&self.pool)
        .await?;

        Ok(rows.into_iter().map(Connection::from).collect())
    }

    pub async fn save(connection: &mut PgConnection, agent: &Connection) -> Result<(), SaveError> {
        let statement = if agent.version().is_new() {
            "insert into oauth_grants (user_id, client_id, id, scope, granted_ms, last_used_ms, version)
             values ($1, $2, $3, $4, $5, $6, $7 + 1)"
        } else {
            "update oauth_grants set id = $3, scope = $4, granted_ms = $5, last_used_ms = $6, revoked_ms = null,
                    version = version + 1
             where user_id = $1 and client_id = $2 and version = $7"
        };

        let written = sqlx::query(statement)
            .bind(agent.account().uuid())
            .bind(agent.client().as_str())
            .bind(agent.id().uuid())
            .bind(agent.scope().text())
            .bind(agent.granted_at().get())
            .bind(agent.last_used_at().get())
            .bind(agent.version().get())
            .execute(connection)
            .await
            .map_err(|error| SaveError::new(Self::TABLE, error))?;

        SaveError::unless_one(Self::TABLE, written.rows_affected())
    }

    pub async fn end(
        connection: &mut PgConnection,
        agent: &Connection,
        now: EpochMillis,
    ) -> Result<(), SaveError> {
        let written = sqlx::query(
            "update oauth_grants set revoked_ms = $4, version = version + 1
             where user_id = $1 and client_id = $2 and version = $3 and revoked_ms is null",
        )
        .bind(agent.account().uuid())
        .bind(agent.client().as_str())
        .bind(agent.version().get())
        .bind(now.get())
        .execute(connection)
        .await?;

        SaveError::unless_one(Self::TABLE, written.rows_affected())
    }

    // One of another kind is not found here, and that is no fault.
    pub async fn drop_ended(connection: &mut PgConnection, id: &str) -> Result<(), SaveError> {
        sqlx::query("delete from oauth_grants where id::text = $1 and revoked_ms is not null")
            .bind(id)
            .execute(connection)
            .await?;

        Ok(())
    }
}

#[derive(sqlx::FromRow)]
struct ConnectionRow {
    id: Uuid,
    user_id: Uuid,
    client_id: String,
    scope: String,
    granted_ms: i64,
    last_used_ms: i64,
    revoked_ms: Option<i64>,
    version: i64,
}

impl From<ConnectionRow> for Connection {
    fn from(row: ConnectionRow) -> Self {
        Connection::stored(
            ConnectionId::new(row.id),
            AccountId::new(row.user_id),
            ClientId::stored(row.client_id),
            ToolScope::stored(&row.scope),
            EpochMillis::new(row.granted_ms),
            EpochMillis::new(row.last_used_ms),
            row.revoked_ms.is_some(),
            Version::new(row.version),
        )
    }
}

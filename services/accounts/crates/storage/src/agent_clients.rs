use domain::agent_client::{AgentClient, ClientId, ClientName, RedirectUri};
use domain::clock::EpochMillis;
use sqlx::postgres::{PgConnection, PgPool};

use crate::errors::{SaveError, StoreFault};

// The programs that registered, each written once and never changed.
#[derive(Clone)]
pub struct AgentClientRepository {
    pool: PgPool,
}

impl AgentClientRepository {
    const TABLE: &str = "oauth_clients";

    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn find(&self, id: &ClientId) -> Result<Option<AgentClient>, StoreFault> {
        let mut found = self.find_all(std::slice::from_ref(id)).await?;
        Ok(found.pop())
    }

    pub async fn find_all(&self, ids: &[ClientId]) -> Result<Vec<AgentClient>, StoreFault> {
        let ids: Vec<&str> = ids.iter().map(ClientId::as_str).collect();
        let rows: Vec<AgentClientRow> = sqlx::query_as(
            "select client_id, redirect_uris, client_name from oauth_clients where client_id = any($1)",
        )
        .bind(ids)
        .fetch_all(&self.pool)
        .await?;

        Ok(rows.into_iter().map(AgentClient::from).collect())
    }

    // How many registered after `since` that nobody let in.
    pub async fn count_unapproved(&self, since: EpochMillis) -> Result<i64, StoreFault> {
        let count = sqlx::query_scalar(
            "select count(*) from oauth_clients client
             where client.created_at > to_timestamp($1::bigint / 1000.0)
               and not exists (select from oauth_grants where oauth_grants.client_id = client.client_id)",
        )
        .bind(since.get())
        .fetch_one(&self.pool)
        .await?;

        Ok(count)
    }

    // One that nobody ever let in.
    pub async fn drop_unapproved(
        &self,
        registered_before: EpochMillis,
        most: i64,
    ) -> Result<u64, StoreFault> {
        let dropped = sqlx::query(
            "delete from oauth_clients where client_id in (
                 select client.client_id from oauth_clients client
                 where client.created_at < to_timestamp($1::bigint / 1000.0)
                   and not exists (select from oauth_grants where oauth_grants.client_id = client.client_id)
                 limit $2)",
        )
        .bind(registered_before.get())
        .bind(most)
        .execute(&self.pool)
        .await?;

        Ok(dropped.rows_affected())
    }

    pub async fn insert(
        connection: &mut PgConnection,
        client: &AgentClient,
        now: EpochMillis,
    ) -> Result<(), SaveError> {
        let redirects: Vec<&str> = client.redirects().iter().map(RedirectUri::as_str).collect();
        sqlx::query(
            "insert into oauth_clients (client_id, redirect_uris, client_name, created_at)
             values ($1, $2, $3, to_timestamp($4::bigint / 1000.0))",
        )
        .bind(client.id().as_str())
        .bind(redirects)
        .bind(client.name().as_str())
        .bind(now.get())
        .execute(connection)
        .await
        .map_err(|error| SaveError::new(Self::TABLE, error))?;

        Ok(())
    }
}

#[derive(sqlx::FromRow)]
struct AgentClientRow {
    client_id: String,
    redirect_uris: Vec<String>,
    client_name: String,
}

impl From<AgentClientRow> for AgentClient {
    fn from(row: AgentClientRow) -> Self {
        AgentClient::stored(
            ClientId::stored(row.client_id),
            row.redirect_uris.iter().filter_map(|uri| RedirectUri::parse(uri)).collect(),
            ClientName::stored(row.client_name),
        )
    }
}

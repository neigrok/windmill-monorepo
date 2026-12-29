use domain::account::Account;
use domain::clock::EpochMillis;
use domain::server_event::{EventAuthor, ServerEvent};
use sqlx::postgres::{PgConnection, PgPool};

use crate::errors::{SaveError, StoreFault};

// What people did, by the apps and by the service itself.
#[derive(Clone)]
pub struct EventRepository {
    pool: PgPool,
}

impl EventRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn drop_older(&self, than: EpochMillis, most: i64) -> Result<u64, StoreFault> {
        let dropped = sqlx::query(
            "delete from events where id in (
                 select id from events where ts < to_timestamp($1::bigint / 1000.0) order by id limit $2)",
        )
        .bind(than.get())
        .bind(most)
        .execute(&self.pool)
        .await?;

        Ok(dropped.rows_affected())
    }

    // An event recorded before is not recorded again, though its row be long gone.
    pub async fn record(
        connection: &mut PgConnection,
        event: &ServerEvent,
    ) -> Result<(), SaveError> {
        let (account, nobody) = match &event.author {
            EventAuthor::Account(account) => (Some(account.uuid()), None),
            EventAuthor::Nobody(key) => (None, Some(key)),
        };
        let (names, values): (Vec<&str>, Vec<&str>) = event.properties.iter().copied().unzip();

        sqlx::query(
            "with recorded as (
                 insert into server_event_keys (key) values ($1) on conflict (key) do nothing returning key)
             insert into events (client_ms, session_key, user_id, name, props, server_key)
             select $2, $3, $4, $5, jsonb_object($6::text[], $7::text[]), key from recorded",
        )
        .bind(&event.key)
        .bind(event.occurred_at.get())
        .bind(nobody)
        .bind(account)
        .bind(event.name)
        .bind(names)
        .bind(values)
        .execute(connection)
        .await?;

        Ok(())
    }

    pub async fn forget(connection: &mut PgConnection, account: &Account) -> Result<(), SaveError> {
        sqlx::query("delete from events where user_id = $1")
            .bind(account.id().uuid())
            .execute(connection)
            .await?;

        Ok(())
    }
}

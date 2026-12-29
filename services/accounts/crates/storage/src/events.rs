use domain::account::{Account, AccountId};
use domain::clock::EpochMillis;
use domain::server_event::{EventAuthor, ServerEvent};
use domain::telemetry::{AppEvent, EventBatch, SessionKey, ToldEvent, UntoldEvent};
use sqlx::postgres::{PgConnection, PgPool};
use uuid::Uuid;

use crate::errors::{SaveError, StoreFault};

// What people did, by the apps and by the service itself.
#[derive(Clone)]
pub struct EventRepository {
    pool: PgPool,
}

impl EventRepository {
    const TABLE: &str = "events";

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

    pub async fn count_after(
        &self,
        session: &SessionKey,
        after: EpochMillis,
    ) -> Result<i64, StoreFault> {
        let count = sqlx::query_scalar(
            "select count(*) from events where session_key = $1 and ts > to_timestamp($2::bigint / 1000.0)",
        )
        .bind(session.as_str())
        .bind(after.get())
        .fetch_one(&self.pool)
        .await?;

        Ok(count)
    }

    // The service's own that analytics have not heard, the longest due first.
    pub async fn find_untold(
        &self,
        now: EpochMillis,
        most: i64,
    ) -> Result<Vec<UntoldEvent>, StoreFault> {
        let rows: Vec<UntoldRow> = sqlx::query_as(
            "select server_key, session_key, user_id, name, coalesce(client_ms, 0) as happened_at,
                    coalesce(props::text, '{}') as properties, forward_attempts
             from events where server_key is not null and forwarded_at is null
                 and (next_forward_at is null or next_forward_at <= to_timestamp($1::bigint / 1000.0))
             order by coalesce(next_forward_at, ts), ts, id limit $2",
        )
        .bind(now.get())
        .bind(most)
        .fetch_all(&self.pool)
        .await?;

        Ok(rows.into_iter().map(UntoldEvent::from).collect())
    }

    // None once it is heard, or gone with its account.
    pub async fn find_untold_by_key(&self, key: &str) -> Result<Option<UntoldEvent>, StoreFault> {
        let row: Option<UntoldRow> = sqlx::query_as(
            "select server_key, session_key, user_id, name, coalesce(client_ms, 0) as happened_at,
                    coalesce(props::text, '{}') as properties, forward_attempts
             from events where server_key = $1 and forwarded_at is null",
        )
        .bind(key)
        .fetch_optional(&self.pool)
        .await?;

        Ok(row.map(UntoldEvent::from))
    }

    pub async fn insert(
        connection: &mut PgConnection,
        batch: &EventBatch,
    ) -> Result<(), SaveError> {
        let events = batch.events();
        let happened_at: Vec<i64> = events.iter().map(|event| event.happened_at().get()).collect();
        let names: Vec<&str> = events.iter().map(AppEvent::name).collect();
        let properties: Vec<&str> = events.iter().map(AppEvent::properties).collect();

        sqlx::query(
            "insert into events (client_ms, session_key, user_id, name, props)
             select happened_at, $1, $2, name, properties::jsonb
             from unnest($3::bigint[], $4::text[], $5::text[]) with ordinality as told (happened_at, name, properties, place)
             order by place",
        )
        .bind(batch.session().as_str())
        .bind(batch.account().map(AccountId::uuid))
        .bind(happened_at)
        .bind(names)
        .bind(properties)
        .execute(connection)
        .await?;

        Ok(())
    }

    // The attempts it was loaded with are its version, since each answer counts one.
    pub async fn save_told(
        connection: &mut PgConnection,
        event: &UntoldEvent,
    ) -> Result<(), SaveError> {
        let saved = sqlx::query(
            "update events set forward_attempts = forward_attempts + 1,
                    forwarded_at = to_timestamp($3::bigint / 1000.0), next_forward_at = to_timestamp($4::bigint / 1000.0)
             where server_key = $1 and forward_attempts = $2 - 1 and forwarded_at is null",
        )
        .bind(event.key())
        .bind(event.attempts())
        .bind(event.heard_at().map(EpochMillis::get))
        .bind(event.next_at().map(EpochMillis::get))
        .execute(connection)
        .await?;

        SaveError::unless_one(Self::TABLE, saved.rows_affected())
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

#[derive(sqlx::FromRow)]
struct UntoldRow {
    server_key: String,
    session_key: Option<String>,
    user_id: Option<Uuid>,
    name: String,
    happened_at: i64,
    properties: String,
    forward_attempts: i32,
}

impl From<UntoldRow> for UntoldEvent {
    fn from(row: UntoldRow) -> Self {
        // What is no account's goes by a device's key, and its id there is behind it.
        let id = match &row.session_key {
            Some(device) => format!("{device}:{}", row.server_key),
            None => row.server_key.clone(),
        };
        let event = ToldEvent {
            id,
            device: row.session_key,
            account: row.user_id.map(AccountId::new),
            name: row.name,
            happened_at: EpochMillis::new(row.happened_at),
            properties: row.properties,
        };

        Self::stored(row.server_key, event, row.forward_attempts)
    }
}

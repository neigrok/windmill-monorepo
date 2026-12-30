use domain::account::{AccountId, DisplayName};
use domain::ai_answer::AiAnswer;
use domain::clock::EpochMillis;
use domain::owed::{Owing, ProductService};
use domain::owed_call::{CallKind, Lane, OwedCall};
use domain::sign_in::ForkSource;
use domain::version::Version;
use sqlx::postgres::{PgConnection, PgPool};
use uuid::Uuid;

use crate::errors::{SaveError, StoreFault};

// The calls the product services are owed, one row for each service that a change is to be told to.
#[derive(Clone)]
pub struct OwedCallRepository {
    pool: PgPool,
}

impl OwedCallRepository {
    const TABLE: &str = "owed_service_calls";

    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn find(&self, id: i64) -> Result<Option<OwedCall>, StoreFault> {
        let row: Option<OwedCallRow> = sqlx::query_as(
            "select id, service, kind, target, body, attempts, next_at_ms, last_outcome, acknowledged, version
             from owed_service_calls where id = $1",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;

        row.map(OwedCall::try_from).transpose()
    }

    pub async fn find_plant(
        &self,
        account: AccountId,
        source: &ForkSource,
    ) -> Result<Option<OwedCall>, StoreFault> {
        let row: Option<OwedCallRow> = sqlx::query_as(
            "select id, service, kind, target, body, attempts, next_at_ms, last_outcome, acknowledged, version
             from owed_service_calls where kind = $1 and target = $2",
        )
        .bind(CallKind::PlantSignupFork.name())
        .bind(OwedCall::plant_target(account, source))
        .fetch_optional(&self.pool)
        .await?;

        row.map(OwedCall::try_from).transpose()
    }

    // The earliest first. An answer about Echoes waits until its account's name was told, so it never comes before the account.
    pub async fn find_due(
        &self,
        service: ProductService,
        lane: Lane,
        now: EpochMillis,
        most: i64,
    ) -> Result<Vec<OwedCall>, StoreFault> {
        let kinds: Vec<&str> = lane.kinds().iter().map(|kind| kind.name()).collect();
        let rows: Vec<OwedCallRow> = sqlx::query_as(
            "select id, service, kind, target, body, attempts, next_at_ms, last_outcome, acknowledged, version
             from owed_service_calls owed
             where service = $1 and kind = any($2) and next_at_ms <= $3
               and not (kind = 'put-echoes' and exists (
                   select from owed_service_calls named
                   where named.service = owed.service and named.kind = 'put-account' and named.target = owed.target))
             order by next_at_ms, id limit $4",
        )
        .bind(service.name())
        .bind(kinds)
        .bind(now.get())
        .bind(most)
        .fetch_all(&self.pool)
        .await?;

        rows.into_iter().map(OwedCall::try_from).collect()
    }

    // The accounts whose erasure is already owed.
    pub async fn find_owed_erasures(&self) -> Result<Vec<AccountId>, StoreFault> {
        let ids: Vec<Uuid> = sqlx::query_scalar(
            "select distinct target::uuid from owed_service_calls where kind = $1",
        )
        .bind(CallKind::EraseAccount.name())
        .fetch_all(&self.pool)
        .await?;

        Ok(ids.into_iter().map(AccountId::new).collect())
    }

    // Every call of at most `most` ends of a kind that no service is still to hear of.
    pub async fn find_heard(&self, kind: CallKind, most: i64) -> Result<Vec<OwedCall>, StoreFault> {
        let rows: Vec<OwedCallRow> = sqlx::query_as(
            "select id, service, kind, target, body, attempts, next_at_ms, last_outcome, acknowledged, version
             from owed_service_calls
             where kind = $1 and target in (
                 select target from owed_service_calls where kind = $1
                 group by target having bool_and(acknowledged) order by target limit $2)
             order by target, id",
        )
        .bind(kind.name())
        .bind(most)
        .fetch_all(&self.pool)
        .await?;

        rows.into_iter().map(OwedCall::try_from).collect()
    }

    pub async fn save(connection: &mut PgConnection, call: &OwedCall) -> Result<(), SaveError> {
        let written = sqlx::query(
            "update owed_service_calls set attempts = $3, next_at_ms = $4, last_outcome = $5, acknowledged = $6,
                    version = version + 1
             where id = $1 and version = $2",
        )
        .bind(call.id())
        .bind(call.version().get())
        .bind(call.attempts())
        .bind(call.next_at().map(EpochMillis::get))
        .bind(call.last_outcome())
        .bind(call.is_acknowledged())
        .execute(connection)
        .await?;

        SaveError::unless_one(Self::TABLE, written.rows_affected())
    }

    pub async fn remove(connection: &mut PgConnection, call: &OwedCall) -> Result<(), SaveError> {
        let removed = sqlx::query("delete from owed_service_calls where id = $1 and version = $2")
            .bind(call.id())
            .bind(call.version().get())
            .execute(connection)
            .await?;

        SaveError::unless_one(Self::TABLE, removed.rows_affected())
    }

    pub async fn owe(connection: &mut PgConnection, owing: &Owing) -> Result<(), SaveError> {
        match owing {
            Owing::AccountNamed { account, name } => {
                Self::owe_name(connection, *account, name).await
            }
            Owing::EchoesAnswered {
                account,
                answer,
                answered_at,
            } => Self::owe_echoes(connection, *account, *answer, *answered_at).await,
            Owing::AccountEnded { account } => Self::owe_erasure(connection, *account).await,
            Owing::SessionEnded { session } => {
                Self::owe_revocation(connection, session.uuid()).await
            }
            Owing::KeyEnded { key } => Self::owe_revocation(connection, key.uuid()).await,
            Owing::ConnectionEnded { connection: ended } => {
                Self::owe_revocation(connection, ended.uuid()).await
            }
            Owing::ForkFollowed {
                account,
                source,
                held_until,
            } => Self::owe_plant(connection, *account, source, *held_until).await,
        }
    }

    // A newer name replaces one still owed. The order grows with each, so a service keeps the newest whichever comes last.
    async fn owe_name(
        connection: &mut PgConnection,
        account: AccountId,
        name: &DisplayName,
    ) -> Result<(), SaveError> {
        sqlx::query(
            "with named as materialized (select nextval('roadmap_name_orders') as place)
             insert into owed_service_calls (service, kind, target, body, next_at_ms)
             select service, 'put-account', $1, jsonb_build_object('name', $2::text, 'order', place)::text, 0
             from named, unnest($3::text[]) as service
             on conflict (service, kind, target) do update set body = excluded.body, attempts = 0, last_outcome = '',
                    next_at_ms = greatest(owed_service_calls.next_at_ms, excluded.next_at_ms),
                    version = owed_service_calls.version + 1",
        )
        .bind(account.uuid().to_string())
        .bind(name.as_str())
        .bind(ProductService::ALL.map(ProductService::name))
        .execute(connection)
        .await?;

        Ok(())
    }

    async fn owe_erasure(
        connection: &mut PgConnection,
        account: AccountId,
    ) -> Result<(), SaveError> {
        let account = account.uuid().to_string();
        sqlx::query(
            "delete from owed_service_calls
             where (kind in ('put-account', 'put-echoes') and target = $1)
                or (kind = 'plant-signup-fork' and starts_with(target, $1 || '/'))",
        )
        .bind(&account)
        .execute(&mut *connection)
        .await?;

        sqlx::query(
            "insert into owed_service_calls (service, kind, target, next_at_ms)
             select service, 'erase-account', $1, 0 from unnest($2::text[]) as service
             on conflict (service, kind, target) do nothing",
        )
        .bind(&account)
        .bind(ProductService::ALL.map(ProductService::name))
        .execute(connection)
        .await?;

        Ok(())
    }

    async fn owe_revocation(
        connection: &mut PgConnection,
        credential: Uuid,
    ) -> Result<(), SaveError> {
        sqlx::query(
            "insert into owed_service_calls (service, kind, target, next_at_ms)
             select service, 'revoke-credential', $1, 0 from unnest($2::text[]) as service
             on conflict (service, kind, target) do nothing",
        )
        .bind(credential.to_string())
        .bind(ProductService::ALL.map(ProductService::name))
        .execute(connection)
        .await?;

        Ok(())
    }

    // A newer answer replaces one still owed.
    async fn owe_echoes(
        connection: &mut PgConnection,
        account: AccountId,
        answer: AiAnswer,
        answered_at: EpochMillis,
    ) -> Result<(), SaveError> {
        sqlx::query(
            "insert into owed_service_calls (service, kind, target, body, next_at_ms)
             values ($1, 'put-echoes', $2, jsonb_build_object('on', $3::boolean, 'answeredAt', $4::bigint)::text, 0)
             on conflict (service, kind, target) do update set body = excluded.body, attempts = 0, last_outcome = '',
                    next_at_ms = greatest(owed_service_calls.next_at_ms, excluded.next_at_ms),
                    version = owed_service_calls.version + 1",
        )
        .bind(ProductService::Journal.name())
        .bind(account.uuid().to_string())
        .bind(answer == AiAnswer::On)
        .bind(answered_at.get())
        .execute(connection)
        .await?;

        Ok(())
    }

    // One copy of a roadmap for an account, however often its link is followed.
    async fn owe_plant(
        connection: &mut PgConnection,
        account: AccountId,
        source: &ForkSource,
        held_until: EpochMillis,
    ) -> Result<(), SaveError> {
        sqlx::query(
            "insert into owed_service_calls (service, kind, target, body, next_at_ms)
             values ($1, 'plant-signup-fork', $5,
                     jsonb_build_object('source', $3::text, 'account', $2::text)::text, $4)
             on conflict (service, kind, target) do nothing",
        )
        .bind(ProductService::Roadmap.name())
        .bind(account.uuid().to_string())
        .bind(source.as_str())
        .bind(held_until.get())
        .bind(OwedCall::plant_target(account, source))
        .execute(connection)
        .await?;

        Ok(())
    }
}

#[derive(sqlx::FromRow)]
struct OwedCallRow {
    id: i64,
    service: String,
    kind: String,
    target: String,
    body: String,
    attempts: i32,
    next_at_ms: Option<i64>,
    last_outcome: String,
    acknowledged: bool,
    version: i64,
}

impl TryFrom<OwedCallRow> for OwedCall {
    type Error = StoreFault;

    fn try_from(row: OwedCallRow) -> Result<Self, StoreFault> {
        let service = ProductService::parse(&row.service).ok_or(StoreFault::Unread {
            column: "owed_service_calls.service",
        })?;
        let kind = CallKind::parse(&row.kind).ok_or(StoreFault::Unread {
            column: "owed_service_calls.kind",
        })?;

        Ok(OwedCall::stored(
            row.id,
            service,
            kind,
            row.target,
            row.body,
            row.attempts,
            row.next_at_ms.map(EpochMillis::new),
            row.last_outcome,
            row.acknowledged,
            Version::new(row.version),
        ))
    }
}

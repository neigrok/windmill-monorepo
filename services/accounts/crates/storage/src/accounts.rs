use domain::account::{Account, AccountId, Close, DisplayName, Email};
use domain::clock::EpochMillis;
use domain::version::Version;
use sqlx::postgres::{PgConnection, PgPool};
use uuid::Uuid;

use crate::errors::{OptimisticLockingError, SaveError, StoreFault};

#[derive(Clone)]
pub struct AccountRepository {
    pool: PgPool,
}

impl AccountRepository {
    const TABLE: &str = "users";

    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn find(&self, id: AccountId) -> Result<Option<Account>, StoreFault> {
        let row: Option<AccountRow> = sqlx::query_as(
            "select id, email::text as email, name, version,
                    (extract(epoch from deleted_at) * 1000)::bigint as closed_ms,
                    (extract(epoch from closes_at) * 1000)::bigint as final_ms
             from users where id = $1",
        )
        .bind(id.uuid())
        .fetch_optional(&self.pool)
        .await?;

        Ok(row.map(Account::from))
    }

    pub async fn find_by_email(&self, email: &Email) -> Result<Option<Account>, StoreFault> {
        let row: Option<AccountRow> = sqlx::query_as(
            "select id, email::text as email, name, version,
                    (extract(epoch from deleted_at) * 1000)::bigint as closed_ms,
                    (extract(epoch from closes_at) * 1000)::bigint as final_ms
             from users where email = $1::text::citext",
        )
        .bind(email.as_str())
        .fetch_optional(&self.pool)
        .await?;

        Ok(row.map(Account::from))
    }

    pub async fn find_all(&self, ids: &[AccountId]) -> Result<Vec<Account>, StoreFault> {
        let ids: Vec<Uuid> = ids.iter().map(|id| id.uuid()).collect();
        let rows: Vec<AccountRow> = sqlx::query_as(
            "select id, email::text as email, name, version,
                    (extract(epoch from deleted_at) * 1000)::bigint as closed_ms,
                    (extract(epoch from closes_at) * 1000)::bigint as final_ms
             from users where id = any($1) order by id",
        )
        .bind(ids)
        .fetch_all(&self.pool)
        .await?;

        Ok(rows.into_iter().map(Account::from).collect())
    }

    // Those whose close is final, the earliest first, without the ones named.
    pub async fn find_final(
        &self,
        now: EpochMillis,
        without: &[AccountId],
        most: i64,
    ) -> Result<Vec<Account>, StoreFault> {
        let without: Vec<Uuid> = without.iter().map(|id| id.uuid()).collect();
        let rows: Vec<AccountRow> = sqlx::query_as(
            "select id, email::text as email, name, version,
                    (extract(epoch from deleted_at) * 1000)::bigint as closed_ms,
                    (extract(epoch from closes_at) * 1000)::bigint as final_ms
             from users
             where deleted_at is not null and closes_at <= to_timestamp($1::bigint / 1000.0) and id <> all($2)
             order by closes_at, id limit $3",
        )
        .bind(now.get())
        .bind(without)
        .bind(most)
        .fetch_all(&self.pool)
        .await?;

        Ok(rows.into_iter().map(Account::from).collect())
    }

    // Those of them that stand here, closed ones too.
    pub async fn find_standing(&self, ids: &[AccountId]) -> Result<Vec<AccountId>, StoreFault> {
        let ids: Vec<Uuid> = ids.iter().map(|id| id.uuid()).collect();
        let standing: Vec<Uuid> =
            sqlx::query_scalar("select id from users where id = any($1) order by id")
                .bind(ids)
                .fetch_all(&self.pool)
                .await?;

        Ok(standing.into_iter().map(AccountId::new).collect())
    }

    // An erasure of any of them waits until this transaction is over.
    pub async fn hold(connection: &mut PgConnection, ids: &[AccountId]) -> Result<(), SaveError> {
        let ids: Vec<Uuid> = ids.iter().map(|id| id.uuid()).collect();
        let held = sqlx::query("select from users where id = any($1) order by id for key share")
            .bind(&ids)
            .execute(connection)
            .await?;

        if held.rows_affected() == ids.len() as u64 {
            return Ok(());
        }
        Err(SaveError::Moved(OptimisticLockingError::new(Self::TABLE)))
    }

    // Its sessions, doors, keys and connections go with the row.
    pub async fn erase(connection: &mut PgConnection, account: &Account) -> Result<(), SaveError> {
        let erased = sqlx::query("delete from users where id = $1 and version = $2")
            .bind(account.id().uuid())
            .bind(account.version().get())
            .execute(connection)
            .await?;

        SaveError::unless_one(Self::TABLE, erased.rows_affected())
    }

    // A rollback's server refuses a code or a token of before the last close, by the generation.
    pub async fn save(connection: &mut PgConnection, account: &Account) -> Result<(), SaveError> {
        let closed_at = account.close().map(|close| close.closed_at().get());
        let final_at = account.close().map(|close| close.final_at().get());
        let statement = if account.version().is_new() {
            "insert into users (id, email, name, deleted_at, closes_at, version)
             values ($1, $2::text::citext, $3, to_timestamp($4::bigint / 1000.0), to_timestamp($5::bigint / 1000.0), $6 + 1)"
        } else {
            "update users set email = $2::text::citext, name = $3, deleted_at = to_timestamp($4::bigint / 1000.0),
                    closes_at = to_timestamp($5::bigint / 1000.0), version = version + 1,
                    oauth_generation = oauth_generation
                        + case when deleted_at is null and $4::bigint is not null then 1 else 0 end
             where id = $1 and version = $6"
        };

        let written = sqlx::query(statement)
            .bind(account.id().uuid())
            .bind(account.email().as_str())
            .bind(account.name().as_str())
            .bind(closed_at)
            .bind(final_at)
            .bind(account.version().get())
            .execute(connection)
            .await
            .map_err(|error| SaveError::new(Self::TABLE, error))?;

        SaveError::unless_one(Self::TABLE, written.rows_affected())
    }
}

#[derive(sqlx::FromRow)]
struct AccountRow {
    id: Uuid,
    email: String,
    name: String,
    version: i64,
    closed_ms: Option<i64>,
    final_ms: Option<i64>,
}

impl From<AccountRow> for Account {
    fn from(row: AccountRow) -> Self {
        let close = row.closed_ms.map(|closed_ms| {
            let closed_at = EpochMillis::new(closed_ms);
            let final_at = row.final_ms.map(EpochMillis::new);
            Close::stored(closed_at, final_at.unwrap_or(closed_at.after(Close::GRACE)))
        });

        Account::stored(
            AccountId::new(row.id),
            Email::stored(row.email),
            DisplayName::stored(row.name),
            close,
            Version::new(row.version),
        )
    }
}

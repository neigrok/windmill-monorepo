use domain::account::AccountId;
use domain::clock::EpochMillis;
use domain::installation::Installation;
use domain::secrets::Digest;
use domain::version::Version;
use sqlx::postgres::{PgConnection, PgPool};
use uuid::Uuid;

use crate::errors::{SaveError, StoreFault};

// The apps that asked signed out, and the account each belongs to since. That is a row of its own, which outlives the account.
#[derive(Clone)]
pub struct InstallationRepository {
    pool: PgPool,
}

impl InstallationRepository {
    const TABLE: &str = "ai_installations";

    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn find(&self, credential: &Digest) -> Result<Option<Installation>, StoreFault> {
        let row: Option<(i64, i64, Option<String>)> = sqlx::query_as(
            "select created_at_ms, version, (select account_id from ai_installation_accounts where device_id = id)
             from ai_installations where token_digest = $1",
        )
        .bind(credential.as_str())
        .fetch_optional(&self.pool)
        .await?;
        let Some((created_at, version, account)) = row else {
            return Ok(None);
        };

        let account = account.map(|account| Uuid::parse_str(&account)).transpose();
        let account = account.map_err(|_| StoreFault::Unread {
            column: "ai_installation_accounts.account_id",
        })?;
        Ok(Some(Installation::stored(
            credential.clone(),
            EpochMillis::new(created_at),
            account.map(AccountId::new),
            Version::new(version),
        )))
    }

    pub async fn save(
        connection: &mut PgConnection,
        installation: &Installation,
        now: EpochMillis,
    ) -> Result<(), SaveError> {
        let statement = if installation.version().is_new() {
            "insert into ai_installations (id, token_digest, created_at_ms, version) values ($1, $2, $3, $4 + 1)"
        } else {
            "update ai_installations set version = version + 1
             where id = $1 and token_digest = $2 and created_at_ms = $3 and version = $4"
        };
        let written = sqlx::query(statement)
            .bind(installation.id().as_str())
            .bind(installation.credential().as_str())
            .bind(installation.created_at().get())
            .bind(installation.version().get())
            .execute(&mut *connection)
            .await
            .map_err(|error| SaveError::new(Self::TABLE, error))?;
        SaveError::unless_one(Self::TABLE, written.rows_affected())?;

        let Some(account) = installation.account() else {
            return Ok(());
        };
        sqlx::query(
            "insert into ai_installation_accounts (device_id, account_id, bound_at_ms) values ($1, $2, $3)
             on conflict (device_id) do nothing",
        )
        .bind(installation.id().as_str())
        .bind(account.uuid().to_string())
        .bind(now.get())
        .execute(connection)
        .await?;
        Ok(())
    }
}

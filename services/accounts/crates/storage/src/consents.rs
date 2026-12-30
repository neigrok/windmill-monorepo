use domain::account::AccountId;
use domain::agent_client::ClientId;
use domain::clock::EpochMillis;
use domain::consent::{Challenge, Consent};
use domain::secrets::Digest;
use domain::tool_scope::ToolScope;
use sqlx::postgres::{PgConnection, PgPool};
use uuid::Uuid;

use crate::errors::{SaveError, StoreFault};

// The codes agents have yet to bring. One is written once and then deleted, so it carries no version.
#[derive(Clone)]
pub struct ConsentRepository {
    pool: PgPool,
}

impl ConsentRepository {
    const TABLE: &str = "oauth_codes";

    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn find(&self, code: &Digest) -> Result<Option<Consent>, StoreFault> {
        let row: Option<ConsentRow> = sqlx::query_as(
            "select code_hash, client_id, user_id, session_hash, redirect_uri, code_challenge, resource, scope, expires_ms
             from oauth_codes where code_hash = $1 and session_hash is not null",
        )
        .bind(code.as_str())
        .fetch_optional(&self.pool)
        .await?;

        Ok(row.map(Consent::from))
    }

    pub async fn find_by_client(
        &self,
        account: AccountId,
        client: &ClientId,
    ) -> Result<Vec<Consent>, StoreFault> {
        let rows: Vec<ConsentRow> = sqlx::query_as(
            "select code_hash, client_id, user_id, session_hash, redirect_uri, code_challenge, resource, scope, expires_ms
             from oauth_codes where user_id = $1 and client_id = $2 and session_hash is not null order by code_hash",
        )
        .bind(account.uuid())
        .bind(client.as_str())
        .fetch_all(&self.pool)
        .await?;

        Ok(rows.into_iter().map(Consent::from).collect())
    }

    pub async fn find_by_account(&self, account: AccountId) -> Result<Vec<Consent>, StoreFault> {
        let rows: Vec<ConsentRow> = sqlx::query_as(
            "select code_hash, client_id, user_id, session_hash, redirect_uri, code_challenge, resource, scope, expires_ms
             from oauth_codes where user_id = $1 and session_hash is not null order by code_hash",
        )
        .bind(account.uuid())
        .fetch_all(&self.pool)
        .await?;

        Ok(rows.into_iter().map(Consent::from).collect())
    }

    pub async fn drop_expired(&self, now: EpochMillis, most: i64) -> Result<u64, StoreFault> {
        let dropped = sqlx::query(
            "delete from oauth_codes where code_hash in (select code_hash from oauth_codes where expires_ms <= $1 limit $2)",
        )
        .bind(now.get())
        .bind(most)
        .execute(&self.pool)
        .await?;

        Ok(dropped.rows_affected())
    }

    // A rollback's server refuses a code whose account was closed since, by its generation.
    pub async fn insert(connection: &mut PgConnection, consent: &Consent) -> Result<(), SaveError> {
        sqlx::query(
            "insert into oauth_codes (code_hash, client_id, user_id, session_hash, redirect_uri, code_challenge, resource,
                                      scope, expires_ms, account_generation)
             values ($1, $2, $3, $4, $5, $6, $7, $8, $9, (select oauth_generation from users where id = $3))",
        )
        .bind(consent.code().as_str())
        .bind(consent.client().as_str())
        .bind(consent.account().uuid())
        .bind(consent.session().as_str())
        .bind(consent.redirect())
        .bind(consent.challenge().as_str())
        .bind(consent.resource())
        .bind(consent.scope().text())
        .bind(consent.expires_at().get())
        .execute(connection)
        .await
        .map_err(|error| SaveError::new(Self::TABLE, error))?;

        Ok(())
    }

    pub async fn spend(connection: &mut PgConnection, consent: &Consent) -> Result<(), SaveError> {
        let spent = sqlx::query("delete from oauth_codes where code_hash = $1")
            .bind(consent.code().as_str())
            .execute(connection)
            .await?;

        SaveError::unless_one(Self::TABLE, spent.rows_affected())
    }
}

#[derive(sqlx::FromRow)]
struct ConsentRow {
    code_hash: String,
    client_id: String,
    user_id: Uuid,
    session_hash: String,
    redirect_uri: String,
    code_challenge: String,
    resource: String,
    scope: String,
    expires_ms: i64,
}

impl From<ConsentRow> for Consent {
    fn from(row: ConsentRow) -> Self {
        Consent::stored(
            Digest::stored(row.code_hash),
            ClientId::stored(row.client_id),
            AccountId::new(row.user_id),
            Digest::stored(row.session_hash),
            row.redirect_uri,
            Challenge::stored(row.code_challenge),
            row.resource,
            ToolScope::stored(&row.scope),
            EpochMillis::new(row.expires_ms),
        )
    }
}

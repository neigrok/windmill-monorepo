use domain::account::Email;
use domain::clock::EpochMillis;
use domain::secrets::Digest;
use domain::sign_in::{ForkSource, Mailbox, SignInMail};
use domain::version::Version;
use sqlx::postgres::{PgConnection, PgPool};

use crate::errors::{SaveError, StoreFault};

#[derive(Clone)]
pub struct SignInMailRepository {
    pool: PgPool,
}

impl SignInMailRepository {
    const TABLE: &str = "magic_links";

    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn find_by_link(&self, link: &Digest) -> Result<Option<SignInMail>, StoreFault> {
        let row: Option<SignInMailRow> = sqlx::query_as(
            "select token_hash, code_hash, email::text as email, ordinal, fork_source, created_ms, expires_ms,
                    consumed_ms, attempts, version
             from magic_links where token_hash = $1",
        )
        .bind(link.as_str())
        .fetch_optional(&self.pool)
        .await?;

        Ok(row.map(SignInMail::from))
    }

    pub async fn find_mailbox(&self, email: &Email) -> Result<Mailbox, StoreFault> {
        let rows: Vec<SignInMailRow> = sqlx::query_as(
            "select token_hash, code_hash, email::text as email, ordinal, fork_source, created_ms, expires_ms,
                    consumed_ms, attempts, version
             from magic_links where email = $1::text::citext",
        )
        .bind(email.as_str())
        .fetch_all(&self.pool)
        .await?;

        Ok(Mailbox::new(
            email.clone(),
            rows.into_iter().map(SignInMail::from).collect(),
        ))
    }

    pub async fn drop_expired(&self, now: EpochMillis, most: i64) -> Result<u64, StoreFault> {
        let dropped = sqlx::query(
            "delete from magic_links where token_hash in (select token_hash from magic_links where expires_ms <= $1 limit $2)",
        )
        .bind(now.get())
        .bind(most)
        .execute(&self.pool)
        .await?;

        Ok(dropped.rows_affected())
    }

    pub async fn save(connection: &mut PgConnection, mail: &SignInMail) -> Result<(), SaveError> {
        let statement = if mail.version().is_new() {
            "insert into magic_links (token_hash, code_hash, email, ordinal, fork_source, created_ms, expires_ms,
                                      consumed_ms, attempts, version)
             values ($1, $2, $3::text::citext, $4, $5, $6, $7, $8, $9, $10 + 1)"
        } else {
            "update magic_links set code_hash = $2, email = $3::text::citext, ordinal = nullif($4, 0), fork_source = $5,
                    created_ms = $6, expires_ms = $7, consumed_ms = $8, attempts = $9, version = version + 1
             where token_hash = $1 and version = $10"
        };

        let written = sqlx::query(statement)
            .bind(mail.link().as_str())
            .bind(mail.code().map(Digest::as_str))
            .bind(mail.email().as_str())
            .bind(mail.ordinal())
            .bind(mail.fork_source().map(ForkSource::as_str))
            .bind(mail.created_at().get())
            .bind(mail.expires_at().get())
            .bind(mail.spent_at().map(EpochMillis::get))
            .bind(mail.tries() as i32)
            .bind(mail.version().get())
            .execute(connection)
            .await
            .map_err(|error| SaveError::new(Self::TABLE, error))?;

        SaveError::unless_one(Self::TABLE, written.rows_affected())
    }
}

#[derive(sqlx::FromRow)]
struct SignInMailRow {
    token_hash: String,
    code_hash: Option<String>,
    email: String,
    ordinal: Option<i64>,
    fork_source: Option<String>,
    created_ms: i64,
    expires_ms: i64,
    consumed_ms: Option<i64>,
    attempts: i32,
    version: i64,
}

impl From<SignInMailRow> for SignInMail {
    fn from(row: SignInMailRow) -> Self {
        SignInMail::stored(
            Digest::stored(row.token_hash),
            row.code_hash.map(Digest::stored),
            Email::stored(row.email),
            row.ordinal.unwrap_or_default(),
            row.fork_source.as_deref().and_then(ForkSource::parse),
            EpochMillis::new(row.created_ms),
            EpochMillis::new(row.expires_ms),
            row.consumed_ms.map(EpochMillis::new),
            row.attempts.unsigned_abs(),
            Version::new(row.version),
        )
    }
}

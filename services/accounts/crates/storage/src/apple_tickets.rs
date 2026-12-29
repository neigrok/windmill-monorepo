use domain::account::{DisplayName, Email};
use domain::apple_ticket::{AppleTicket, AppleTickets};
use domain::clock::EpochMillis;
use domain::door::{ProviderAddress, Subject};
use domain::secrets::{Digest, SealedSecret};
use domain::version::Version;
use sqlx::postgres::{PgConnection, PgPool};

use crate::errors::{SaveError, StoreFault};

#[derive(Clone)]
pub struct AppleTicketRepository {
    pool: PgPool,
}

impl AppleTicketRepository {
    const TABLE: &str = "apple_tickets";

    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn find(&self, digest: &Digest) -> Result<Option<AppleTicket>, StoreFault> {
        let row: Option<AppleTicketRow> = sqlx::query_as(
            "select token_hash, subject, email, relay, name, seal_key, refresh_token_sealed, expires_ms, consumed_ms, version
             from apple_tickets where token_hash = $1",
        )
        .bind(digest.as_str())
        .fetch_optional(&self.pool)
        .await?;

        Ok(row.map(AppleTicket::from))
    }

    pub async fn find_unspent(&self, subject: &Subject) -> Result<AppleTickets, StoreFault> {
        let rows: Vec<AppleTicketRow> = sqlx::query_as(
            "select token_hash, subject, email, relay, name, seal_key, refresh_token_sealed, expires_ms, consumed_ms, version
             from apple_tickets where subject = $1 and consumed_ms is null order by token_hash",
        )
        .bind(subject.as_str())
        .fetch_all(&self.pool)
        .await?;

        Ok(AppleTickets::new(
            rows.into_iter().map(AppleTicket::from).collect(),
        ))
    }

    pub async fn drop_expired(&self, now: EpochMillis, most: i64) -> Result<u64, StoreFault> {
        let dropped = sqlx::query(
            "delete from apple_tickets where token_hash in (select token_hash from apple_tickets where expires_ms <= $1 limit $2)",
        )
        .bind(now.get())
        .bind(most)
        .execute(&self.pool)
        .await?;

        Ok(dropped.rows_affected())
    }

    pub async fn save(
        connection: &mut PgConnection,
        ticket: &AppleTicket,
    ) -> Result<(), SaveError> {
        let statement = if ticket.version().is_new() {
            "insert into apple_tickets (token_hash, subject, email, relay, name, seal_key, refresh_token_sealed,
                                        expires_ms, consumed_ms, version)
             values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10 + 1)"
        } else {
            "update apple_tickets set subject = $2, email = $3, relay = $4, name = $5, seal_key = $6,
                    refresh_token_sealed = $7, expires_ms = $8, consumed_ms = $9, version = version + 1
             where token_hash = $1 and version = $10"
        };

        let written = sqlx::query(statement)
            .bind(ticket.digest().as_str())
            .bind(ticket.subject().as_str())
            .bind(ticket.email().as_str())
            .bind(ticket.address().is_relay())
            .bind(ticket.name().map(DisplayName::as_str).unwrap_or_default())
            .bind(ticket.refresh_token().map(|token| token.key_id.as_str()))
            .bind(ticket.refresh_token().map(|token| token.sealed.as_str()))
            .bind(ticket.expires_at().get())
            .bind(ticket.spent_at().map(EpochMillis::get))
            .bind(ticket.version().get())
            .execute(connection)
            .await
            .map_err(|error| SaveError::new(Self::TABLE, error))?;

        SaveError::unless_one(Self::TABLE, written.rows_affected())
    }
}

#[derive(sqlx::FromRow)]
struct AppleTicketRow {
    token_hash: String,
    subject: String,
    email: String,
    relay: bool,
    name: String,
    seal_key: Option<String>,
    refresh_token_sealed: Option<String>,
    expires_ms: i64,
    consumed_ms: Option<i64>,
    version: i64,
}

impl From<AppleTicketRow> for AppleTicket {
    fn from(row: AppleTicketRow) -> Self {
        let token = row.seal_key.zip(row.refresh_token_sealed);
        AppleTicket::stored(
            Digest::stored(row.token_hash),
            Subject::stored(row.subject),
            ProviderAddress::new(Email::stored(row.email), row.relay),
            Some(row.name).filter(|name| !name.is_empty()).map(DisplayName::stored),
            token.map(|(key_id, sealed)| SealedSecret { key_id, sealed }),
            EpochMillis::new(row.expires_ms),
            row.consumed_ms.map(EpochMillis::new),
            Version::new(row.version),
        )
    }
}

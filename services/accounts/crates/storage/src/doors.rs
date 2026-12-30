use domain::account::{AccountId, Email};
use domain::door::{AppleTokens, Door, Provider, ProviderAddress, Subject};
use domain::secrets::SealedSecret;
use domain::version::Version;
use sqlx::postgres::{PgConnection, PgPool};
use uuid::Uuid;

use crate::errors::{SaveError, StoreFault};

#[derive(Clone)]
pub struct DoorRepository {
    pool: PgPool,
}

impl DoorRepository {
    const TABLE: &str = "user_identities";

    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn find(
        &self,
        provider: Provider,
        subject: &Subject,
    ) -> Result<Option<Door>, StoreFault> {
        let row: Option<DoorRow> = sqlx::query_as(
            "select provider, subject, user_id, email_at_link, relay, seal_key, refresh_token_sealed, browser_seal_key,
                    browser_refresh_token_sealed, version
             from user_identities where provider = $1 and subject = $2",
        )
        .bind(provider.name())
        .bind(subject.as_str())
        .fetch_optional(&self.pool)
        .await?;

        row.map(Door::try_from).transpose()
    }

    pub async fn find_by_account(&self, account: AccountId) -> Result<Vec<Door>, StoreFault> {
        let rows: Vec<DoorRow> = sqlx::query_as(
            "select provider, subject, user_id, email_at_link, relay, seal_key, refresh_token_sealed, browser_seal_key,
                    browser_refresh_token_sealed, version
             from user_identities where user_id = $1 order by provider, created_at, subject",
        )
        .bind(account.uuid())
        .fetch_all(&self.pool)
        .await?;

        rows.into_iter().map(Door::try_from).collect()
    }

    pub async fn save(connection: &mut PgConnection, door: &Door) -> Result<(), SaveError> {
        let statement = if door.version().is_new() {
            "insert into user_identities (provider, subject, user_id, email_at_link, relay, seal_key,
                                          refresh_token_sealed, browser_seal_key, browser_refresh_token_sealed, version)
             values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10 + 1)"
        } else {
            "update user_identities set user_id = $3, email_at_link = $4, relay = $5, seal_key = $6,
                    refresh_token_sealed = $7, browser_seal_key = $8, browser_refresh_token_sealed = $9, version = version + 1
             where provider = $1 and subject = $2 and version = $10"
        };

        let app = door.refresh_tokens().app();
        let browser = door.refresh_tokens().browser();
        let written = sqlx::query(statement)
            .bind(door.provider().name())
            .bind(door.subject().as_str())
            .bind(door.account().uuid())
            .bind(door.address().email().as_str())
            .bind(door.address().is_relay())
            .bind(app.map(|token| token.key_id.as_str()))
            .bind(app.map(|token| token.sealed.as_str()))
            .bind(browser.map(|token| token.key_id.as_str()))
            .bind(browser.map(|token| token.sealed.as_str()))
            .bind(door.version().get())
            .execute(connection)
            .await
            .map_err(|error| SaveError::new(Self::TABLE, error))?;

        SaveError::unless_one(Self::TABLE, written.rows_affected())
    }

    // A door that held Apple's token owes Apple its end, which the table's trigger records.
    pub async fn remove(connection: &mut PgConnection, door: &Door) -> Result<(), SaveError> {
        let removed = sqlx::query(
            "delete from user_identities where provider = $1 and subject = $2 and version = $3",
        )
        .bind(door.provider().name())
        .bind(door.subject().as_str())
        .bind(door.version().get())
        .execute(connection)
        .await?;

        SaveError::unless_one(Self::TABLE, removed.rows_affected())
    }
}

#[derive(sqlx::FromRow)]
struct DoorRow {
    provider: String,
    subject: String,
    user_id: Uuid,
    email_at_link: String,
    relay: bool,
    seal_key: Option<String>,
    refresh_token_sealed: Option<String>,
    browser_seal_key: Option<String>,
    browser_refresh_token_sealed: Option<String>,
    version: i64,
}

impl TryFrom<DoorRow> for Door {
    type Error = StoreFault;

    fn try_from(row: DoorRow) -> Result<Self, StoreFault> {
        let provider = Provider::parse(&row.provider).ok_or(StoreFault::Unread {
            column: "user_identities.provider",
        })?;
        let app = row.seal_key.zip(row.refresh_token_sealed);
        let browser = row.browser_seal_key.zip(row.browser_refresh_token_sealed);

        Ok(Door::stored(
            provider,
            Subject::stored(row.subject),
            AccountId::new(row.user_id),
            ProviderAddress::new(Email::stored(row.email_at_link), row.relay),
            AppleTokens::stored(
                app.map(|(key_id, sealed)| SealedSecret { key_id, sealed }),
                browser.map(|(key_id, sealed)| SealedSecret { key_id, sealed }),
            ),
            Version::new(row.version),
        ))
    }
}

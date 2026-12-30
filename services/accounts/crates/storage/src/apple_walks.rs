use domain::account::{DisplayName, Email};
use domain::apple_walk::{AppleWalk, WalkStage};
use domain::clock::EpochMillis;
use domain::door::{AppleClient, Identity, Provider, ProviderAddress, Subject};
use domain::secrets::Digest;
use domain::version::Version;
use sqlx::postgres::{PgConnection, PgPool};

use crate::apple_token::AppleTokenColumns;
use crate::errors::{SaveError, StoreFault};

#[derive(Clone)]
pub struct AppleWalkRepository {
    pool: PgPool,
}

impl AppleWalkRepository {
    const TABLE: &str = "apple_walks";

    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn find(&self, state: &Digest) -> Result<Option<AppleWalk>, StoreFault> {
        let row: Option<AppleWalkRow> = sqlx::query_as(
            "select state_hash, verifier_hash, nonce_hash, stage, return_hash, subject, email, relay, name, seal_key,
                    refresh_token_sealed, token_client, expires_ms, version
             from apple_walks where state_hash = $1",
        )
        .bind(state.as_str())
        .fetch_optional(&self.pool)
        .await?;

        row.map(AppleWalk::try_from).transpose()
    }

    pub async fn find_by_code(&self, code: &Digest) -> Result<Option<AppleWalk>, StoreFault> {
        let row: Option<AppleWalkRow> = sqlx::query_as(
            "select state_hash, verifier_hash, nonce_hash, stage, return_hash, subject, email, relay, name, seal_key,
                    refresh_token_sealed, token_client, expires_ms, version
             from apple_walks where return_hash = $1",
        )
        .bind(code.as_str())
        .fetch_optional(&self.pool)
        .await?;

        row.map(AppleWalk::try_from).transpose()
    }

    pub async fn drop_expired(&self, now: EpochMillis, most: i64) -> Result<u64, StoreFault> {
        let dropped = sqlx::query(
            "delete from apple_walks where state_hash in (select state_hash from apple_walks where expires_ms <= $1 limit $2)",
        )
        .bind(now.get())
        .bind(most)
        .execute(&self.pool)
        .await?;

        Ok(dropped.rows_affected())
    }

    pub async fn save(connection: &mut PgConnection, walk: &AppleWalk) -> Result<(), SaveError> {
        let statement = if walk.version().is_new() {
            "insert into apple_walks (state_hash, verifier_hash, nonce_hash, stage, return_hash, subject, email, relay, name,
                                      seal_key, refresh_token_sealed, token_client, expires_ms, version)
             values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14 + 1)"
        } else {
            "update apple_walks set verifier_hash = $2, nonce_hash = $3, stage = $4, return_hash = $5, subject = $6, email = $7,
                    relay = $8, name = $9, seal_key = $10, refresh_token_sealed = $11, token_client = $12, expires_ms = $13,
                    version = version + 1
             where state_hash = $1 and version = $14"
        };
        let (stage, code, identity) = match walk.stage() {
            WalkStage::Away => ("away", None, None),
            WalkStage::Heard => ("heard", None, None),
            WalkStage::Proven { code, identity } => ("proven", Some(code), Some(identity)),
        };
        let address = identity.and_then(|identity| identity.address.as_ref());
        let name = identity.and_then(|identity| identity.name.as_ref());
        let token = identity.and_then(|identity| identity.refresh_token.as_ref());

        let written = sqlx::query(statement)
            .bind(walk.state().as_str())
            .bind(walk.verifier().as_str())
            .bind(walk.nonce().as_str())
            .bind(stage)
            .bind(code.map(Digest::as_str))
            .bind(identity.map(|identity| identity.subject.as_str()))
            .bind(address.map(|address| address.email().as_str()))
            .bind(address.is_some_and(ProviderAddress::is_relay))
            .bind(name.map(DisplayName::as_str))
            .bind(token.map(|token| token.sealed.key_id.as_str()))
            .bind(token.map(|token| token.sealed.sealed.as_str()))
            .bind(token.map_or(AppleClient::Browser, |token| token.client).name())
            .bind(walk.expires_at().get())
            .bind(walk.version().get())
            .execute(connection)
            .await
            .map_err(|error| SaveError::new(Self::TABLE, error))?;

        SaveError::unless_one(Self::TABLE, written.rows_affected())
    }

    pub async fn remove(connection: &mut PgConnection, walk: &AppleWalk) -> Result<(), SaveError> {
        let removed = sqlx::query("delete from apple_walks where state_hash = $1 and version = $2")
            .bind(walk.state().as_str())
            .bind(walk.version().get())
            .execute(connection)
            .await?;

        SaveError::unless_one(Self::TABLE, removed.rows_affected())
    }
}

#[derive(sqlx::FromRow)]
struct AppleWalkRow {
    state_hash: String,
    verifier_hash: String,
    nonce_hash: String,
    stage: String,
    return_hash: Option<String>,
    subject: Option<String>,
    email: Option<String>,
    relay: bool,
    name: Option<String>,
    #[sqlx(flatten)]
    token: AppleTokenColumns,
    expires_ms: i64,
    version: i64,
}

impl TryFrom<AppleWalkRow> for AppleWalk {
    type Error = StoreFault;

    fn try_from(row: AppleWalkRow) -> Result<Self, StoreFault> {
        let relay = row.relay;
        let stage = match (row.stage.as_str(), row.return_hash, row.subject) {
            ("away", None, None) => WalkStage::Away,
            ("heard", None, None) => WalkStage::Heard,
            ("proven", Some(code), Some(subject)) => WalkStage::Proven {
                code: Digest::stored(code),
                identity: Identity {
                    provider: Provider::Apple,
                    subject: Subject::stored(subject),
                    address: row
                        .email
                        .map(|email| ProviderAddress::new(Email::stored(email), relay)),
                    name: row.name.map(DisplayName::stored),
                    refresh_token: row.token.token()?,
                },
            },
            (_, _, _) => {
                return Err(StoreFault::Unread {
                    column: "apple_walks.stage",
                });
            }
        };

        Ok(AppleWalk::stored(
            Digest::stored(row.state_hash),
            Digest::stored(row.verifier_hash),
            Digest::stored(row.nonce_hash),
            stage,
            EpochMillis::new(row.expires_ms),
            Version::new(row.version),
        ))
    }
}

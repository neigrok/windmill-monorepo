use domain::account::AccountId;
use domain::clock::EpochMillis;
use domain::secrets::Digest;
use domain::session::{ReplicaId, Session, SessionId, SessionReplicas, UserAgent};
use domain::version::Version;
use sqlx::postgres::{PgConnection, PgPool};
use uuid::Uuid;

use crate::errors::{SaveError, StoreFault};

// A session that has ended is found by nobody. Its row stays until every product service has heard of it.
#[derive(Clone)]
pub struct SessionRepository {
    pool: PgPool,
}

impl SessionRepository {
    const TABLE: &str = "sessions";

    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn find(&self, id: SessionId) -> Result<Option<Session>, StoreFault> {
        let row: Option<SessionRow> = sqlx::query_as(
            "select id, token_hash, user_id, user_agent, last_seen_ms, expires_ms, roadmap_replica, gym_replica,
                    journal_replica, version, (extract(epoch from created_at) * 1000)::bigint as created_ms
             from sessions where id = $1 and revoked_ms is null",
        )
        .bind(id.uuid())
        .fetch_optional(&self.pool)
        .await?;

        Ok(row.map(Session::from))
    }

    pub async fn find_by_digest(&self, digest: &Digest) -> Result<Option<Session>, StoreFault> {
        let row: Option<SessionRow> = sqlx::query_as(
            "select id, token_hash, user_id, user_agent, last_seen_ms, expires_ms, roadmap_replica, gym_replica,
                    journal_replica, version, (extract(epoch from created_at) * 1000)::bigint as created_ms
             from sessions where token_hash = $1 and revoked_ms is null",
        )
        .bind(digest.as_str())
        .fetch_optional(&self.pool)
        .await?;

        Ok(row.map(Session::from))
    }

    pub async fn find_by_digests(&self, digests: &[Digest]) -> Result<Vec<Session>, StoreFault> {
        let digests: Vec<&str> = digests.iter().map(Digest::as_str).collect();
        let rows: Vec<SessionRow> = sqlx::query_as(
            "select id, token_hash, user_id, user_agent, last_seen_ms, expires_ms, roadmap_replica, gym_replica,
                    journal_replica, version, (extract(epoch from created_at) * 1000)::bigint as created_ms
             from sessions where token_hash = any($1) and revoked_ms is null order by id",
        )
        .bind(digests)
        .fetch_all(&self.pool)
        .await?;

        Ok(rows.into_iter().map(Session::from).collect())
    }

    // The one used last comes first.
    pub async fn find_by_account(&self, account: AccountId) -> Result<Vec<Session>, StoreFault> {
        let rows: Vec<SessionRow> = sqlx::query_as(
            "select id, token_hash, user_id, user_agent, last_seen_ms, expires_ms, roadmap_replica, gym_replica,
                    journal_replica, version, (extract(epoch from created_at) * 1000)::bigint as created_ms
             from sessions where user_id = $1 and revoked_ms is null
             order by greatest(last_seen_ms, (extract(epoch from created_at) * 1000)::bigint) desc, id",
        )
        .bind(account.uuid())
        .fetch_all(&self.pool)
        .await?;

        Ok(rows.into_iter().map(Session::from).collect())
    }

    pub async fn save(connection: &mut PgConnection, session: &Session) -> Result<(), SaveError> {
        let replicas = session.replicas();
        let statement = if session.version().is_new() {
            "insert into sessions (id, token_hash, user_id, user_agent, created_at, last_seen_ms, expires_ms,
                                   roadmap_replica, gym_replica, journal_replica, version)
             values ($1, $2, $3, $4, to_timestamp($5::bigint / 1000.0), $6, $7, $8, $9, $10, $11 + 1)"
        } else {
            "update sessions set token_hash = $2, user_id = $3, user_agent = $4,
                    created_at = to_timestamp($5::bigint / 1000.0), last_seen_ms = $6, expires_ms = $7,
                    roadmap_replica = $8, gym_replica = $9, journal_replica = $10, version = version + 1
             where id = $1 and version = $11 and revoked_ms is null"
        };

        let written = sqlx::query(statement)
            .bind(session.id().uuid())
            .bind(session.digest().as_str())
            .bind(session.account().uuid())
            .bind(session.user_agent().as_str())
            .bind(session.created_at().get())
            .bind(session.last_seen_at().get())
            .bind(session.expires_at().get())
            .bind(replicas.roadmap.as_ref().map(ReplicaId::as_str))
            .bind(replicas.gym.as_ref().map(ReplicaId::as_str))
            .bind(replicas.journal.as_ref().map(ReplicaId::as_str))
            .bind(session.version().get())
            .execute(connection)
            .await
            .map_err(|error| SaveError::new(Self::TABLE, error))?;

        SaveError::unless_one(Self::TABLE, written.rows_affected())
    }

    pub async fn end(
        connection: &mut PgConnection,
        session: &Session,
        now: EpochMillis,
    ) -> Result<(), SaveError> {
        let written = sqlx::query(
            "update sessions set revoked_ms = $3, version = version + 1
             where id = $1 and version = $2 and revoked_ms is null",
        )
        .bind(session.id().uuid())
        .bind(session.version().get())
        .bind(now.get())
        .execute(connection)
        .await?;

        SaveError::unless_one(Self::TABLE, written.rows_affected())
    }

    // One of another kind is not found here, and that is no fault.
    pub async fn drop_ended(connection: &mut PgConnection, id: &str) -> Result<(), SaveError> {
        sqlx::query("delete from sessions where id::text = $1 and revoked_ms is not null")
            .bind(id)
            .execute(connection)
            .await?;

        Ok(())
    }
}

#[derive(sqlx::FromRow)]
struct SessionRow {
    id: Uuid,
    token_hash: String,
    user_id: Uuid,
    user_agent: String,
    created_ms: i64,
    last_seen_ms: i64,
    expires_ms: i64,
    roadmap_replica: Option<String>,
    gym_replica: Option<String>,
    journal_replica: Option<String>,
    version: i64,
}

impl From<SessionRow> for Session {
    fn from(row: SessionRow) -> Self {
        // Rows from before last_seen_ms hold 0 there, and were seen when they were made.
        let last_seen_ms = if row.last_seen_ms == 0 {
            row.created_ms
        } else {
            row.last_seen_ms
        };

        Session::stored(
            SessionId::new(row.id),
            Digest::stored(row.token_hash),
            AccountId::new(row.user_id),
            UserAgent::new(row.user_agent),
            EpochMillis::new(row.created_ms),
            EpochMillis::new(last_seen_ms),
            EpochMillis::new(row.expires_ms),
            SessionReplicas {
                roadmap: row.roadmap_replica.map(ReplicaId::stored),
                gym: row.gym_replica.map(ReplicaId::stored),
                journal: row.journal_replica.map(ReplicaId::stored),
            },
            Version::new(row.version),
        )
    }
}

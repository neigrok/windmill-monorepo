use domain::restore_key::{PublicHalf, RestoreKey, RestoreKeyId};
use domain::session::SessionId;
use domain::version::Version;
use sqlx::postgres::{PgConnection, PgPool};
use uuid::Uuid;

use crate::errors::{SaveError, StoreFault};

// One key for a session. Whether that session still lives is the session's to say.
#[derive(Clone)]
pub struct RestoreKeyRepository {
    pool: PgPool,
}

impl RestoreKeyRepository {
    const TABLE: &str = "restore_keys";

    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn find(&self, id: &RestoreKeyId) -> Result<Option<RestoreKey>, StoreFault> {
        let row: Option<RestoreKeyRow> = sqlx::query_as(
            "select key_id, public_half, session_id, version from restore_keys where key_id = $1",
        )
        .bind(id.as_str())
        .fetch_optional(&self.pool)
        .await?;

        row.map(RestoreKey::try_from).transpose()
    }

    pub async fn find_by_session(
        &self,
        session: SessionId,
    ) -> Result<Option<RestoreKey>, StoreFault> {
        let row: Option<RestoreKeyRow> = sqlx::query_as(
            "select key_id, public_half, session_id, version from restore_keys where session_id = $1",
        )
        .bind(session.uuid())
        .fetch_optional(&self.pool)
        .await?;

        row.map(RestoreKey::try_from).transpose()
    }

    pub async fn save(connection: &mut PgConnection, key: &RestoreKey) -> Result<(), SaveError> {
        let statement = if key.version().is_new() {
            "insert into restore_keys (session_id, key_id, public_half, version) values ($1, $2, $3, $4 + 1)"
        } else {
            "update restore_keys set key_id = $2, public_half = $3, version = version + 1
             where session_id = $1 and version = $4"
        };

        let written = sqlx::query(statement)
            .bind(key.session().uuid())
            .bind(key.id().as_str())
            .bind(key.public_half().as_bytes())
            .bind(key.version().get())
            .execute(connection)
            .await
            .map_err(|error| SaveError::new(Self::TABLE, error))?;

        SaveError::unless_one(Self::TABLE, written.rows_affected())
    }
}

#[derive(sqlx::FromRow)]
struct RestoreKeyRow {
    key_id: String,
    public_half: Vec<u8>,
    session_id: Uuid,
    version: i64,
}

impl TryFrom<RestoreKeyRow> for RestoreKey {
    type Error = StoreFault;

    fn try_from(row: RestoreKeyRow) -> Result<Self, StoreFault> {
        let public_half = PublicHalf::stored(&row.public_half).ok_or(StoreFault::Unread {
            column: "restore_keys.public_half",
        })?;

        Ok(RestoreKey::stored(
            RestoreKeyId::stored(row.key_id),
            public_half,
            SessionId::new(row.session_id),
            Version::new(row.version),
        ))
    }
}

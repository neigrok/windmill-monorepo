use crate::StoreError;
use sqlx::{ConnectOptions, Connection, PgConnection, postgres::PgConnectOptions};
use std::{future::Future, str::FromStr, time::Duration};

// Advisory locks are scoped to their database, so this key, "analytic" in ASCII, is the service's alone.
const SERVICE_LOCK: i64 = 7_020_655_987_639_216_483;
const CONNECT_DEADLINE: Duration = Duration::from_secs(10);

#[derive(Clone)]
pub struct Store {
    options: PgConnectOptions,
}

impl Store {
    pub fn new(url: &str) -> Result<Self, StoreError> {
        let options = PgConnectOptions::from_str(url)
            .map_err(|_| StoreError::Configuration)?
            .application_name("analytics")
            .disable_statement_logging();
        Ok(Self { options })
    }

    // A session whose every statement ends at `deadline`: the server cancels it there, and one the server no longer
    // answers fails there.
    pub async fn connect(&self, deadline: Duration) -> Result<Session, StoreError> {
        let options = self
            .options
            .clone()
            .options([("statement_timeout", deadline.as_millis())]);
        let connection = bounded(CONNECT_DEADLINE, PgConnection::connect_with(&options)).await?;
        Ok(Session {
            connection,
            deadline,
        })
    }
}

pub struct Session {
    connection: PgConnection,
    deadline: Duration,
}

impl Session {
    pub async fn migrate(&mut self) -> Result<(), StoreError> {
        // `run` takes any `Acquire`, whose bound makes its future not Send; sqlx keeps `run_direct` public for this.
        let migration = sqlx::migrate!().run_direct(None, &mut self.connection, false);
        bounded(self.deadline, migration).await
    }

    // Takes the lock when it is free and never waits on the server for it: a busy lock hands the session back.
    pub async fn try_lock(mut self) -> Result<LockAttempt, StoreError> {
        let attempt = sqlx::query_scalar("SELECT pg_try_advisory_lock($1)")
            .bind(SERVICE_LOCK)
            .fetch_one(&mut self.connection);
        if bounded(self.deadline, attempt).await? {
            return Ok(LockAttempt::Held(Lock { session: self }));
        }
        Ok(LockAttempt::Busy(self))
    }

    pub async fn close(self) {
        let _ = self.connection.close().await;
    }
}

pub enum LockAttempt {
    Held(Lock),
    Busy(Session),
}

// The session that holds the lock: it is held while the session lives, and released when the session ends.
pub struct Lock {
    session: Session,
}

impl Lock {
    pub async fn beat(&mut self) -> Result<(), StoreError> {
        let beat = sqlx::query(
            "INSERT INTO heartbeat (beat_at) VALUES (now()) \
             ON CONFLICT (singleton) DO UPDATE SET beat_at = excluded.beat_at",
        )
        .execute(&mut self.session.connection);
        bounded(self.session.deadline, beat).await?;
        Ok(())
    }

    pub async fn release(self) {
        self.session.close().await;
    }
}

async fn bounded<T, E>(
    deadline: Duration,
    work: impl Future<Output = Result<T, E>>,
) -> Result<T, StoreError>
where
    StoreError: From<E>,
{
    Ok(tokio::time::timeout(deadline, work)
        .await
        .map_err(|_| StoreError::Timeout)??)
}

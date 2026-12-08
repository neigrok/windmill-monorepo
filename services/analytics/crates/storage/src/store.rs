use crate::StoreError;
use sqlx::{ConnectOptions, Connection, PgConnection, postgres::PgConnectOptions};
use std::{future::Future, str::FromStr, time::Duration};

// Advisory locks are scoped to their database, so this key, "analytic" in ASCII, is the service's alone.
const SERVICE_LOCK: i64 = 7_020_655_987_639_216_483;
const CONNECT_DEADLINE: Duration = Duration::from_secs(10);
const BEAT_DEADLINE: Duration = Duration::from_secs(10);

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

    pub async fn connect(&self) -> Result<Session, StoreError> {
        let connection =
            bounded(CONNECT_DEADLINE, PgConnection::connect_with(&self.options)).await?;
        Ok(Session { connection })
    }
}

pub struct Session {
    connection: PgConnection,
}

impl Session {
    pub async fn migrate(&mut self) -> Result<(), StoreError> {
        // `run` takes any `Acquire`, whose bound makes its future not Send; sqlx keeps `run_direct` public for this.
        sqlx::migrate!()
            .run_direct(None, &mut self.connection, false)
            .await?;
        Ok(())
    }

    pub async fn try_lock(mut self) -> Result<LockAttempt, StoreError> {
        let held: bool = sqlx::query_scalar("SELECT pg_try_advisory_lock($1)")
            .bind(SERVICE_LOCK)
            .fetch_one(&mut self.connection)
            .await?;
        if held {
            return Ok(LockAttempt::Held(Lock::taken(self.connection).await?));
        }
        Ok(LockAttempt::Busy(Waiting {
            connection: self.connection,
        }))
    }

    pub async fn close(self) {
        let _ = self.connection.close().await;
    }
}

pub enum LockAttempt {
    Held(Lock),
    Busy(Waiting),
}

pub struct Waiting {
    connection: PgConnection,
}

impl Waiting {
    pub async fn wait(mut self) -> Result<Lock, StoreError> {
        sqlx::query("SELECT pg_advisory_lock($1)")
            .bind(SERVICE_LOCK)
            .execute(&mut self.connection)
            .await?;
        Lock::taken(self.connection).await
    }
}

// The session that holds the lock: it is held while the session lives, and released when the session ends.
pub struct Lock {
    connection: PgConnection,
}

impl Lock {
    async fn taken(mut connection: PgConnection) -> Result<Self, StoreError> {
        sqlx::query("SET statement_timeout = '5s'")
            .execute(&mut connection)
            .await?;
        Ok(Self { connection })
    }

    pub async fn beat(&mut self) -> Result<(), StoreError> {
        let beat = sqlx::query(
            "INSERT INTO heartbeat (beat_at) VALUES (now()) \
             ON CONFLICT (singleton) DO UPDATE SET beat_at = excluded.beat_at",
        )
        .execute(&mut self.connection);
        bounded(BEAT_DEADLINE, beat).await?;
        Ok(())
    }

    pub async fn release(self) {
        let _ = self.connection.close().await;
    }
}

async fn bounded<T>(
    deadline: Duration,
    work: impl Future<Output = Result<T, sqlx::Error>>,
) -> Result<T, StoreError> {
    Ok(tokio::time::timeout(deadline, work)
        .await
        .map_err(|_| StoreError::Timeout)??)
}

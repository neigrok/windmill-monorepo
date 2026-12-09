use crate::StoreError;
use analytics_domain::{ReadState, Reading, UnixMillis};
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

    // Keeps a reading in one transaction (spec §4): one the source answered adds its samples and moves the source's last
    // good read, one that failed keeps its cause. It commits only while `still_held` answers that the process holds the
    // lock it read under (INV-8), and otherwise writes nothing.
    pub async fn record(
        &mut self,
        reading: &Reading,
        still_held: impl Fn() -> bool,
    ) -> Result<Recorded, StoreError> {
        let source = reading.source.as_str();
        let at = reading.at.0;
        let write = async {
            let mut transaction = self.connection.begin().await?;
            let last_ok: Option<i64> = match &reading.outcome {
                Ok(answer) => {
                    let samples = &answer.samples;
                    let metrics: Vec<&str> = samples.iter().map(|sample| sample.metric.key()).collect();
                    let subjects: Vec<Option<&str>> =
                        samples.iter().map(|sample| sample.metric.subject()).collect();
                    let values: Vec<i64> = samples.iter().map(|sample| sample.value).collect();
                    sqlx::query(
                        "INSERT INTO samples (metric, subject, read_at_ms, value) \
                         SELECT metric, subject, $1, value FROM UNNEST($2::text[], $3::text[], $4::bigint[]) \
                         AS sample (metric, subject, value)",
                    )
                    .bind(at)
                    .bind(metrics)
                    .bind(subjects)
                    .bind(values)
                    .execute(&mut *transaction)
                    .await?;
                    // Two processes may both count themselves holders for a moment (INV-8), so the last good read only moves on.
                    sqlx::query_scalar(
                        "INSERT INTO sources (source, last_ok_ms) VALUES ($1, $2) ON CONFLICT (source) \
                         DO UPDATE SET last_ok_ms = GREATEST(sources.last_ok_ms, excluded.last_ok_ms) RETURNING last_ok_ms",
                    )
                    .bind(source)
                    .bind(at)
                    .fetch_one(&mut *transaction)
                    .await?
                }
                // Like the last good read, the last failure only moves on, and its cause with it.
                Err(cause) => {
                    sqlx::query_scalar(
                        "INSERT INTO sources (source, last_failed_ms, last_cause) VALUES ($1, $2, $3) \
                         ON CONFLICT (source) DO UPDATE SET \
                         last_failed_ms = GREATEST(sources.last_failed_ms, excluded.last_failed_ms), \
                         last_cause = CASE WHEN sources.last_failed_ms > excluded.last_failed_ms \
                         THEN sources.last_cause ELSE excluded.last_cause END RETURNING last_ok_ms",
                    )
                    .bind(source)
                    .bind(at)
                    .bind(cause.to_string())
                    .fetch_one(&mut *transaction)
                    .await?
                }
            };
            if !still_held() {
                transaction.rollback().await?;
                return Ok(Recorded::Dropped);
            }
            transaction.commit().await?;
            Ok::<_, sqlx::Error>(Recorded::Kept(ReadState {
                source: reading.source,
                last_ok: last_ok.map(UnixMillis),
            }))
        };
        bounded(self.deadline, write).await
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

// What became of a reading handed to the store: kept, with what the store then knows of its source, or dropped because
// the process lost the lock it read under before the reading could commit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recorded {
    Kept(ReadState),
    Dropped,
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

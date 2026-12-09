use crate::StoreError;
use analytics_domain::{
    ClosedDay, Counted, CursorMove, DAYS_BACK, Day, EventId, Metric, ReadState, Reading, Sample,
    UnixMillis,
};
use sqlx::{ConnectOptions, Connection, PgConnection, postgres::PgConnectOptions};
use std::{collections::HashSet, future::Future, str::FromStr, time::Duration};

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

    // What the service holds of the backend's counts: where its cursor over events stands, and the latest DAYS_BACK closed
    // days it has counted. A reading at an earlier instant may count an older day again; `record` keeps its first count.
    pub async fn counted(&mut self) -> Result<Counted, StoreError> {
        let load = async {
            let cursor: Option<i64> = sqlx::query_scalar("SELECT event_id FROM events_cursor")
                .fetch_optional(&mut self.connection)
                .await?;
            let days: Vec<i32> = sqlx::query_scalar(
                "SELECT DISTINCT day - date '1970-01-01' FROM day_counts ORDER BY 1 DESC LIMIT $1",
            )
            .bind(i64::from(DAYS_BACK))
            .fetch_all(&mut self.connection)
            .await?;
            Ok::<_, sqlx::Error>(Counted {
                cursor: cursor.map(EventId),
                days: days.into_iter().map(Day).collect(),
            })
        };
        bounded(self.deadline, load).await
    }

    // The closed days' counts of `metrics` whose day closed after `after` and by `until`, each at the instant its day
    // closed in the owner's time zone, as a count rule and the report window them; the earliest first.
    pub async fn day_counts(
        &mut self,
        metrics: &[Metric],
        after: UnixMillis,
        until: UnixMillis,
    ) -> Result<Vec<(UnixMillis, Sample)>, StoreError> {
        let load = sqlx::query_as::<_, (i64, String, Option<String>, i64)>(
            "SELECT closes_at_ms, metric, subject, value FROM day_counts \
             WHERE closes_at_ms > $1 AND closes_at_ms <= $2 ORDER BY closes_at_ms, metric, subject",
        )
        .bind(after.0)
        .bind(until.0)
        .fetch_all(&mut self.connection);
        let rows = bounded(self.deadline, load).await?;
        let mut counts = Vec::new();
        for (closes_at, key, subject, value) in rows {
            let metric = Metric::parse(&key, subject.as_deref()).ok_or(StoreError::Decode)?;
            if metrics.contains(&metric) {
                counts.push((UnixMillis(closes_at), Sample { metric, value }));
            }
        }
        Ok(counts)
    }

    // Keeps a reading in one transaction (spec §4): one the source answered adds its samples, its closed days that are not
    // counted yet and, while the service's cursor over events still stands where the step began, the step's counts and
    // the cursor's move, which never takes it back but after a restore; and it moves the source's last good read. One
    // that failed keeps its cause. It commits only while `still_held` answers that the process holds the lock it read
    // under (INV-8), and otherwise writes nothing.
    pub async fn record(
        &mut self,
        reading: &Reading,
        still_held: impl Fn() -> bool,
    ) -> Result<Recorded, StoreError> {
        let source = reading.source.as_str();
        let at = reading.at.0;
        let write = async {
            let mut transaction = self.connection.begin().await?;
            let (last_ok, samples_kept, days_kept): (Option<i64>, u64, u64) = match &reading.outcome
            {
                Ok(answer) => {
                    let mut samples: Vec<&Sample> = answer.samples.iter().collect();
                    if let Some(step) = &answer.events {
                        // Two processes may both count themselves holders for a moment (INV-8): only the first to move the
                        // cursor from where the step began keeps it, so no event is counted twice. A step never takes the
                        // cursor back, whatever instant its reading began at; a restore alone does.
                        let moved = match step.cursor {
                            CursorMove::Place { at } => sqlx::query(
                                "INSERT INTO events_cursor (event_id) VALUES ($1) ON CONFLICT (singleton) DO NOTHING",
                            )
                            .bind(at.0)
                            .execute(&mut *transaction)
                            .await?,
                            CursorMove::Count { from, through } => sqlx::query(
                                "UPDATE events_cursor SET event_id = $2 WHERE event_id = $1 AND $2 >= $1",
                            )
                            .bind(from.0)
                            .bind(through.0)
                            .execute(&mut *transaction)
                            .await?,
                            CursorMove::Restore { from, at } => sqlx::query(
                                "UPDATE events_cursor SET event_id = $2 WHERE event_id = $1",
                            )
                            .bind(from.0)
                            .bind(at.0)
                            .execute(&mut *transaction)
                            .await?,
                        };
                        if moved.rows_affected() == 1 {
                            samples.extend(&step.samples);
                        }
                    }
                    let metrics: Vec<&str> =
                        samples.iter().map(|sample| sample.metric.key()).collect();
                    let subjects: Vec<Option<&str>> = samples
                        .iter()
                        .map(|sample| sample.metric.subject())
                        .collect();
                    let values: Vec<i64> = samples.iter().map(|sample| sample.value).collect();
                    let samples_kept = sqlx::query(
                        "INSERT INTO samples (metric, subject, read_at_ms, value) \
                         SELECT metric, subject, $1, value FROM UNNEST($2::text[], $3::text[], $4::bigint[]) \
                         AS sample (metric, subject, value)",
                    )
                    .bind(at)
                    .bind(metrics)
                    .bind(subjects)
                    .bind(values)
                    .execute(&mut *transaction)
                    .await?
                    .rows_affected();
                    let counts: Vec<(ClosedDay, &Sample)> = answer
                        .days
                        .iter()
                        .flat_map(|counted| {
                            counted
                                .samples
                                .iter()
                                .map(|sample| (counted.closed, sample))
                        })
                        .collect();
                    // A day already counted keeps its first count.
                    let days_kept: Vec<i32> = sqlx::query_scalar(
                        "INSERT INTO day_counts (day, metric, subject, value, closes_at_ms, read_at_ms) \
                         SELECT date '1970-01-01' + day, metric, subject, value, closes_at_ms, $1 \
                         FROM UNNEST($2::int4[], $3::text[], $4::text[], $5::bigint[], $6::bigint[]) \
                         AS count (day, metric, subject, value, closes_at_ms) \
                         ON CONFLICT DO NOTHING RETURNING day - date '1970-01-01'",
                    )
                    .bind(at)
                    .bind(counts.iter().map(|(closed, _)| closed.day.0).collect::<Vec<i32>>())
                    .bind(counts.iter().map(|(_, sample)| sample.metric.key()).collect::<Vec<&str>>())
                    .bind(
                        counts
                            .iter()
                            .map(|(_, sample)| sample.metric.subject())
                            .collect::<Vec<Option<&str>>>(),
                    )
                    .bind(counts.iter().map(|(_, sample)| sample.value).collect::<Vec<i64>>())
                    .bind(counts.iter().map(|(closed, _)| closed.closes_at.0).collect::<Vec<i64>>())
                    .fetch_all(&mut *transaction)
                    .await?;
                    let day_samples_kept = days_kept.len() as u64;
                    let days_kept = days_kept.into_iter().collect::<HashSet<i32>>().len() as u64;
                    // Two processes may both count themselves holders for a moment (INV-8), so the last good read only moves on.
                    let last_ok = sqlx::query_scalar(
                        "INSERT INTO sources (source, last_ok_ms) VALUES ($1, $2) ON CONFLICT (source) \
                         DO UPDATE SET last_ok_ms = GREATEST(sources.last_ok_ms, excluded.last_ok_ms) RETURNING last_ok_ms",
                    )
                    .bind(source)
                    .bind(at)
                    .fetch_one(&mut *transaction)
                    .await?;
                    (last_ok, samples_kept + day_samples_kept, days_kept)
                }
                // Like the last good read, the last failure only moves on, and its cause with it.
                Err(cause) => {
                    let last_ok = sqlx::query_scalar(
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
                    .await?;
                    (last_ok, 0, 0)
                }
            };
            if !still_held() {
                transaction.rollback().await?;
                return Ok(Recorded::Dropped);
            }
            transaction.commit().await?;
            Ok::<_, sqlx::Error>(Recorded::Kept {
                state: ReadState {
                    source: reading.source,
                    last_ok: last_ok.map(UnixMillis),
                },
                samples: samples_kept,
                days: days_kept,
            })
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

// What became of a reading handed to the store: kept, with what the store then knows of its source and how many samples
// and closed days it added, a day or a step another reading kept first adding none; or dropped because the process lost
// the lock it read under before the reading could commit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recorded {
    Kept {
        state: ReadState,
        samples: u64,
        days: u64,
    },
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

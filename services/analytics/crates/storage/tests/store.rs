use analytics_domain::{
    Answer, Cause, Metric, NanoUsd, Pool, Provider, ReadState, Reading, Sample, Source, UnixMillis,
};
use analytics_storage::{Lock, LockAttempt, Recorded, Session, Store, StoreError};
use sqlx::{Connection, PgConnection};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

struct Database {
    name: String,
    url: String,
    source: String,
}

impl Database {
    async fn new() -> Self {
        let source = std::env::var("ANALYTICS_TEST_DATABASE_URL")
            .expect("storage tests need a disposable PostgreSQL in ANALYTICS_TEST_DATABASE_URL");
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("analytics_store_{}_{nanos}_{next}", std::process::id());
        let mut admin = PgConnection::connect(&source).await.unwrap();
        sqlx::query(sqlx::AssertSqlSafe(format!("CREATE DATABASE {name}")))
            .execute(&mut admin)
            .await
            .unwrap();
        let (base, _) = source.rsplit_once('/').unwrap();
        Self {
            url: format!("{base}/{name}"),
            name,
            source,
        }
    }

    async fn admin(&self) -> PgConnection {
        PgConnection::connect(&self.url).await.unwrap()
    }

    async fn finish(self) {
        let mut admin = PgConnection::connect(&self.source).await.unwrap();
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "DROP DATABASE {} WITH (FORCE)",
            self.name
        )))
        .execute(&mut admin)
        .await
        .unwrap();
    }
}

async fn held(store: &Store) -> Lock {
    match store
        .connect(Duration::from_secs(2))
        .await
        .unwrap()
        .try_lock()
        .await
        .unwrap()
    {
        LockAttempt::Held(lock) => lock,
        LockAttempt::Busy(_) => panic!("the lock is free"),
    }
}

async fn busy(session: Session) -> Session {
    match session.try_lock().await.unwrap() {
        LockAttempt::Held(_) => panic!("another session holds the lock"),
        LockAttempt::Busy(session) => session,
    }
}

// The lock and its waiters in `database`, as the server counts them: (granted, waiting).
async fn advisory_locks(admin: &mut PgConnection, database: &Database) -> (i64, i64) {
    sqlx::query_as(
        "SELECT count(*) FILTER (WHERE granted), count(*) FILTER (WHERE NOT granted) FROM pg_locks \
         WHERE locktype = 'advisory' AND database = (SELECT oid FROM pg_database WHERE datname = $1)",
    )
    .bind(&database.name)
    .fetch_one(admin)
    .await
    .unwrap()
}

async fn migrated(database: &Database) -> Store {
    let store = Store::new(&database.url).unwrap();
    let mut session = store.connect(Duration::from_secs(2)).await.unwrap();
    session.migrate().await.unwrap();
    session.close().await;
    store
}

#[tokio::test]
async fn the_migration_applies_to_an_empty_database_and_running_it_again_changes_nothing() {
    let database = Database::new().await;
    migrated(&database).await;
    migrated(&database).await;

    let mut admin = database.admin().await;
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT table_name::text FROM information_schema.tables WHERE table_schema = 'public' ORDER BY 1",
    )
    .fetch_all(&mut admin)
    .await
    .unwrap();
    let columns: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT column_name::text, data_type::text, is_nullable::text FROM information_schema.columns \
         WHERE table_name = 'heartbeat' ORDER BY ordinal_position",
    )
    .fetch_all(&mut admin)
    .await
    .unwrap();
    let applied: Vec<(i64, bool)> =
        sqlx::query_as("SELECT version, success FROM _sqlx_migrations ORDER BY version")
            .fetch_all(&mut admin)
            .await
            .unwrap();
    assert_eq!(
        tables,
        ["_sqlx_migrations", "heartbeat", "samples", "sources"]
    );
    assert_eq!(
        columns,
        [
            ("singleton".into(), "boolean".into(), "NO".into()),
            (
                "beat_at".into(),
                "timestamp with time zone".into(),
                "NO".into()
            ),
        ]
    );
    assert_eq!(applied, [(1, true), (2, true)]);
    admin.close().await.unwrap();
    database.finish().await;
}

#[tokio::test]
async fn a_second_session_is_refused_the_lock_without_waiting_on_the_server_and_takes_it_once_the_first_ends()
 {
    let database = Database::new().await;
    let store = migrated(&database).await;
    let mut first = held(&store).await;
    first.beat().await.unwrap();

    let mut admin = database.admin().await;
    let mut asking = busy(busy(store.connect(Duration::from_secs(2)).await.unwrap()).await).await;
    let while_refused = advisory_locks(&mut admin, &database).await;
    first.release().await;
    let released = Instant::now();
    let mut second = loop {
        match asking.try_lock().await.unwrap() {
            LockAttempt::Held(lock) => break lock,
            LockAttempt::Busy(session) => asking = session,
        }
        assert!(
            released.elapsed() < Duration::from_secs(2),
            "the lock stays taken after the first session ends"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    second.beat().await.unwrap();
    let beats: i64 = sqlx::query_scalar("SELECT count(*) FROM heartbeat")
        .fetch_one(&mut admin)
        .await
        .unwrap();
    let after = advisory_locks(&mut admin, &database).await;

    assert_eq!(while_refused, (1, 0));
    assert_eq!(beats, 1);
    assert_eq!(after, (1, 0));
    second.release().await;
    admin.close().await.unwrap();
    database.finish().await;
}

#[tokio::test]
async fn a_migration_that_cannot_take_its_own_lock_ends_at_its_deadline_and_leaves_nothing_waiting()
{
    let database = Database::new().await;
    let store = Store::new(&database.url).unwrap();
    let mut admin = database.admin().await;
    let mut migrating = database.admin().await;
    sqlx::query("SELECT pg_advisory_lock($1)")
        .bind(sqlx_migration_lock(&database.name))
        .execute(&mut migrating)
        .await
        .unwrap();

    let mut session = store.connect(Duration::from_millis(300)).await.unwrap();
    let started = Instant::now();
    let migrated = session.migrate().await;
    let took = started.elapsed();
    session.close().await;
    // The server ends the waiting statement at its statement_timeout, which can come just after the client's deadline.
    let mut left = advisory_locks(&mut admin, &database).await;
    while left != (1, 0) && started.elapsed() < Duration::from_secs(2) {
        tokio::time::sleep(Duration::from_millis(20)).await;
        left = advisory_locks(&mut admin, &database).await;
    }

    assert_eq!(migrated, Err(StoreError::Timeout));
    assert!(
        took < Duration::from_secs(2),
        "the migration ended after {took:?}"
    );
    assert_eq!(left, (1, 0));
    migrating.close().await.unwrap();
    admin.close().await.unwrap();
    database.finish().await;
}

// The advisory lock sqlx's Postgres migrator takes on a database: 0x3d32ad9e times the CRC-32 of the database's name.
fn sqlx_migration_lock(database: &str) -> i64 {
    let mut crc = !0u32;
    for byte in database.bytes() {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    0x3d32_ad9e * i64::from(!crc)
}

#[tokio::test]
async fn a_lock_whose_session_was_ended_fails_its_beat_and_frees_the_lock() {
    let database = Database::new().await;
    let store = migrated(&database).await;
    let mut lock = held(&store).await;
    lock.beat().await.unwrap();

    let mut admin = database.admin().await;
    let ended: Vec<bool> = sqlx::query_scalar(
        "SELECT pg_terminate_backend(pid) FROM pg_locks \
         WHERE locktype = 'advisory' AND granted AND database = (SELECT oid FROM pg_database WHERE datname = $1)",
    )
    .bind(&database.name)
    .fetch_all(&mut admin)
    .await
    .unwrap();
    let lost = lock.beat().await;
    let next = held(&store).await;

    assert_eq!(ended, [true]);
    assert_eq!(
        lost.map_err(|error| error.cause().to_owned()),
        Err("57P01".to_owned())
    );
    next.release().await;
    admin.close().await.unwrap();
    database.finish().await;
}

#[tokio::test]
async fn a_reading_keeps_its_samples_and_the_sources_last_good_read_and_a_failed_one_keeps_its_cause()
 {
    let database = Database::new().await;
    let store = migrated(&database).await;
    let mut session = store.connect(Duration::from_secs(2)).await.unwrap();
    let usd = |amount| NanoUsd::parse(amount).unwrap();
    let reading = |at: i64, outcome| Reading {
        source: Source::Ai,
        at: UnixMillis(at),
        outcome,
    };
    let answer = |samples, ambiguous| Ok(Answer { samples, ambiguous });
    let kept = |last_ok: Option<i64>| {
        Recorded::Kept(ReadState {
            source: Source::Ai,
            last_ok: last_ok.map(UnixMillis),
        })
    };
    let held = || true;
    let lost = || false;

    let never = session
        .record(&reading(1_000, Err(Cause::Connect)), held)
        .await
        .unwrap();
    let partial = session
        .record(
            &reading(
                2_000,
                answer(
                    vec![
                        Sample::money(Metric::PoolSpent(Pool::FreeDay), usd("4.5")),
                        Sample::instant(
                            Metric::PoolResetsAt(Pool::FreeDay),
                            UnixMillis(86_400_000),
                        ),
                        Sample::flag(Metric::FusePaused(Provider::OpenAi), true),
                        Sample::money(Metric::BackgroundHourUsed, usd("0.56015")),
                    ],
                    vec![Pool::BackgroundDay],
                ),
            ),
            held,
        )
        .await
        .unwrap();
    let refused = session
        .record(&reading(3_000, Err(Cause::Status(401))), held)
        .await
        .unwrap();
    let late = session
        .record(
            &reading(
                1_500,
                answer(
                    vec![Sample::money(Metric::BackgroundHourUsed, usd("0"))],
                    vec![],
                ),
            ),
            held,
        )
        .await
        .unwrap();
    let late_failure = session
        .record(&reading(2_500, Err(Cause::Timeout)), held)
        .await
        .unwrap();
    let dropped = [
        session
            .record(
                &reading(
                    4_000,
                    answer(
                        vec![Sample::money(Metric::BackgroundHourUsed, usd("1"))],
                        vec![],
                    ),
                ),
                lost,
            )
            .await
            .unwrap(),
        session
            .record(&reading(5_000, Err(Cause::Decode)), lost)
            .await
            .unwrap(),
    ];
    session.close().await;

    let mut admin = database.admin().await;
    let samples: Vec<(String, Option<String>, i64, i64)> = sqlx::query_as(
        "SELECT metric, subject, read_at_ms, value FROM samples ORDER BY read_at_ms, metric",
    )
    .fetch_all(&mut admin)
    .await
    .unwrap();
    let source: (String, Option<i64>, Option<i64>, Option<String>) =
        sqlx::query_as("SELECT source, last_ok_ms, last_failed_ms, last_cause FROM sources")
            .fetch_one(&mut admin)
            .await
            .unwrap();
    let row = |metric: &str, subject: Option<&str>, at, value| {
        (metric.to_owned(), subject.map(str::to_owned), at, value)
    };
    assert_eq!(
        [never, partial, refused, late, late_failure],
        [
            kept(None),
            kept(Some(2_000)),
            kept(Some(2_000)),
            kept(Some(2_000)),
            kept(Some(2_000))
        ]
    );
    assert_eq!(dropped, [Recorded::Dropped, Recorded::Dropped]);
    assert_eq!(
        samples,
        [
            row("ai.background_hour.used", None, 1_500, 0),
            row("ai.background_hour.used", None, 2_000, 560_150_000),
            row("ai.fuse.paused", Some("openai"), 2_000, 1),
            row("ai.pool.resets_at", Some("free_day"), 2_000, 86_400_000),
            row("ai.pool.spent", Some("free_day"), 2_000, 4_500_000_000),
        ]
    );
    assert_eq!(
        source,
        (
            "ai".to_owned(),
            Some(2_000),
            Some(3_000),
            Some("status_401".to_owned())
        )
    );
    admin.close().await.unwrap();
    database.finish().await;
}

#[test]
fn a_url_that_does_not_parse_is_a_configuration_error() {
    assert_eq!(
        Store::new("not a url").err(),
        Some(StoreError::Configuration)
    );
}

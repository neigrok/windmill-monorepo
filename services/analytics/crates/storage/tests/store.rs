use analytics_storage::{Lock, LockAttempt, Store, StoreError, Waiting};
use sqlx::{Connection, PgConnection};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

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
    match store.connect().await.unwrap().try_lock().await.unwrap() {
        LockAttempt::Held(lock) => lock,
        LockAttempt::Busy(_) => panic!("the lock is free"),
    }
}

async fn busy(store: &Store) -> Waiting {
    match store.connect().await.unwrap().try_lock().await.unwrap() {
        LockAttempt::Held(_) => panic!("another session holds the lock"),
        LockAttempt::Busy(waiting) => waiting,
    }
}

async fn migrated(database: &Database) -> Store {
    let store = Store::new(&database.url).unwrap();
    let mut session = store.connect().await.unwrap();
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
    assert_eq!(tables, ["_sqlx_migrations", "heartbeat"]);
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
    assert_eq!(applied, [(1, true)]);
    admin.close().await.unwrap();
    database.finish().await;
}

#[tokio::test]
async fn a_second_session_waits_for_the_lock_and_takes_it_when_the_first_ends() {
    let database = Database::new().await;
    let store = migrated(&database).await;
    let mut first = held(&store).await;
    first.beat().await.unwrap();

    let mut taking = Box::pin(busy(&store).await.wait());
    let still_waiting = tokio::time::timeout(Duration::from_millis(500), &mut taking).await;
    first.release().await;
    let mut second = tokio::time::timeout(Duration::from_secs(10), taking)
        .await
        .expect("the waiting session takes the lock once the first ends")
        .unwrap();
    second.beat().await.unwrap();

    let mut admin = database.admin().await;
    let beats: i64 = sqlx::query_scalar("SELECT count(*) FROM heartbeat")
        .fetch_one(&mut admin)
        .await
        .unwrap();
    assert!(still_waiting.is_err());
    assert_eq!(beats, 1);
    second.release().await;
    admin.close().await.unwrap();
    database.finish().await;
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

#[test]
fn a_url_that_does_not_parse_is_a_configuration_error() {
    assert_eq!(
        Store::new("not a url").err(),
        Some(StoreError::Configuration)
    );
}

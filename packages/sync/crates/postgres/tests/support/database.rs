use std::sync::Arc;
use std::time::Duration;

use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use sync_conformance::scratch_database::ScratchDatabase;
use sync_core::declarations::registry::Registry;
use sync_core::json::Json;
use sync_postgres::migrate::migrate;
use sync_postgres::store::PgStore;

// A migrated database beside SYNC_TEST_DATABASE_URL's for one test, dropped even if it fails.
pub async fn with_store(test_name: &str, test: impl AsyncFnOnce(PgStore, PgPool)) {
    with_registry_store(test_name, probe_registry(), test).await;
}

// As `with_store`, over a store that reads its rows by the registry given.
pub async fn with_registry_store(
    test_name: &str,
    registry: Arc<Registry>,
    test: impl AsyncFnOnce(PgStore, PgPool),
) {
    let name = format!("sync_pg_test_{test_name}");
    let database = ScratchDatabase::new(ScratchDatabase::VARIABLE, &name).await.unwrap();

    database
        .lend(async |options| {
            let store = PgStore::new(options.clone(), PgPoolOptions::new(), registry);
            let pool = store.pool().clone();
            migrate(&pool).await.unwrap();

            test(store, pool.clone()).await;
            pool.close().await;
        })
        .await
        .unwrap();
}

pub fn probe_registry() -> Arc<Registry> {
    let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
    let document = Json::parse(document).unwrap();
    Arc::new(Registry::load(&document).unwrap())
}

// Waits until so many of the database's sessions wait on a lock: a racing statement has blocked.
pub async fn wait_for_lock_waiters(pool: &PgPool, waiters: i64) {
    for _ in 0..1000 {
        let waiting: i64 = sqlx::query_scalar(
            "select count(*) from pg_stat_activity
             where datname = current_database() and wait_event_type = 'Lock'",
        )
        .fetch_one(pool)
        .await
        .unwrap();
        if waiting == waiters {
            return;
        }

        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    panic!("{waiters} sessions never waited on a lock");
}

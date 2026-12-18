use std::env;
use std::panic::{AssertUnwindSafe, resume_unwind};
use std::process;
use std::sync::Arc;
use std::time::Duration;

use futures_util::FutureExt;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{AssertSqlSafe, Connection, Executor, PgConnection, PgPool};
use sync_core::declarations::registry::Registry;
use sync_core::json::Json;

use crate::migrate::migrate;
use crate::store::PgStore;

#[path = "../tests/support/measured.rs"]
pub mod measured;

// A migrated database beside SYNC_TEST_DATABASE_URL's for a test of what the crate keeps its own, the probe's
// registry over it, dropped even if the test fails.
pub async fn with_store(test_name: &str, test: impl AsyncFnOnce(PgStore, PgPool)) {
    let maintenance: PgConnectOptions = env::var("SYNC_TEST_DATABASE_URL")
        .expect("SYNC_TEST_DATABASE_URL names the database to create test databases beside")
        .parse()
        .unwrap();
    let name = format!("sync_pg_test_{test_name}_{}", process::id());
    let mut admin = PgConnection::connect_with(&maintenance).await.unwrap();

    let document = include_bytes!("../../../../api-contract/sync/probe.registry.json");
    let registry = Arc::new(Registry::load(&Json::parse(document).unwrap()).unwrap());

    let outcome = AssertUnwindSafe(async {
        admin.execute(AssertSqlSafe(format!("create database {name}"))).await.unwrap();
        let options = maintenance.clone().database(&name);
        let store = PgStore::new(options, PgPoolOptions::new(), registry);
        let pool = store.pool().clone();
        migrate(&pool).await.unwrap();

        test(store, pool.clone()).await;
        pool.close().await;
    })
    .catch_unwind()
    .await;

    let drop = format!("drop database if exists {name} with (force)");
    admin.execute(AssertSqlSafe(drop)).await.unwrap();
    if let Err(panic) = outcome {
        resume_unwind(panic);
    }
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

use std::env;
use std::panic::{AssertUnwindSafe, resume_unwind};
use std::process;

use futures_util::FutureExt;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{AssertSqlSafe, Connection, Executor, PgConnection, PgPool};

// An empty database beside SYNC_TEST_DATABASE_URL's for one test, dropped even if it fails.
pub async fn with_database(test_name: &str, test: impl AsyncFnOnce(PgConnectOptions, PgPool)) {
    let maintenance: PgConnectOptions = env::var("SYNC_TEST_DATABASE_URL")
        .expect("SYNC_TEST_DATABASE_URL names the database to create test databases beside")
        .parse()
        .unwrap();
    let name = format!("sync_pg_test_{test_name}_{}", process::id());
    let mut admin = PgConnection::connect_with(&maintenance).await.unwrap();

    let outcome = AssertUnwindSafe(async {
        admin.execute(AssertSqlSafe(format!("create database {name}"))).await.unwrap();
        let options = maintenance.clone().database(&name);
        let pool = PgPoolOptions::new().connect_with(options.clone()).await.unwrap();

        test(options, pool.clone()).await;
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

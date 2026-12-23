use sqlx::PgPool;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sync_conformance::scratch_database::ScratchDatabase;

// An empty database beside SYNC_TEST_DATABASE_URL's for one test, dropped even if it fails.
pub async fn with_database(test_name: &str, test: impl AsyncFnOnce(PgConnectOptions, PgPool)) {
    let name = format!("sync_pg_test_{test_name}");
    let database = ScratchDatabase::new(ScratchDatabase::VARIABLE, &name).await.unwrap();

    database
        .lend(async |options| {
            let pool = PgPoolOptions::new().connect_with(options.clone()).await.unwrap();
            test(options.clone(), pool.clone()).await;
            pool.close().await;
        })
        .await
        .unwrap();
}

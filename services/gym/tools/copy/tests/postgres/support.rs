use std::sync::Arc;

use binding::binding::GymBinding;
use copy::copy::CopyGym;
use copy::report::{CopyReport, Mode};
use copy::source::SourceDatabase;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{Connection, Executor, PgConnection};
use storage::schema::MIGRATOR;
use sync_conformance::scratch_database::ScratchDatabase;
use sync_core::clock::EpochMs;
use sync_postgres::migrate::migrate;
use sync_postgres::store::PgStore;

// The C++ server's database as the fixture holds it, and an empty target as the service migrates it.
pub struct CopyDatabases {
    source: PgConnectOptions,
    target: PgConnectOptions,
}

impl CopyDatabases {
    // What `old_server/pull.py` answered beside the fixture's rows.
    pub fn pulls(&self) -> &'static str {
        include_str!("../../fixture/pulls.jsonl")
    }

    // The copy as the tool runs it, a day after the fixture was made.
    pub fn copy(&self) -> CopyGym {
        let server_now = EpochMs::new(1_798_133_400_000).unwrap();
        CopyGym::new(self.source.clone(), self.target.clone(), server_now).unwrap()
    }

    pub fn source(&self) -> SourceDatabase {
        SourceDatabase::new(self.source.clone())
    }

    // The fixture's share links go, which the service has no table for yet.
    pub async fn drop_links(&self) {
        self.change_source("delete from gym_session_shares; delete from gym_log_shares").await;
    }

    pub async fn change_source(&self, sql: &'static str) {
        let mut source = PgConnection::connect_with(&self.source).await.unwrap();
        source.execute(sql).await.unwrap();
        source.close().await.unwrap();
    }

    // What a query of the target answers, a row a line.
    pub async fn target_lines(&self, sql: &'static str) -> Vec<String> {
        let mut target = PgConnection::connect_with(&self.target).await.unwrap();
        let lines = sqlx::query_scalar(sql).fetch_all(&mut target).await.unwrap();
        target.close().await.unwrap();
        lines
    }

    // How many rows the target's tables hold of what a copy writes.
    pub async fn held(&self) -> String {
        let counts = "select concat_ws(', ',
             (select count(*) from sync.accounts) || ' accounts', (select count(*) from sync.scopes) || ' scopes',
             (select count(*) from sync.rows) || ' rows', (select count(*) from gym.sessions) || ' sessions',
             (select count(*) from gym.sets) || ' sets')";
        self.target_lines(counts).await.remove(0)
    }

    // The words a copy of these pulls stops with, once the target is seen to be as empty as it was.
    pub async fn refusal(&self, pulls: &str) -> String {
        let copied = self.copy().run(pulls.as_bytes(), &mut CopyReport::new(Mode::Copy)).await;
        let refusal = copied.unwrap_err().to_string();

        assert_eq!(
            self.held().await,
            "0 accounts, 0 scopes, 0 rows, 0 sessions, 0 sets"
        );
        refusal
    }
}

// Both databases created for one test, dropped after it whether it passes or not.
pub async fn with_databases<T>(test_name: &str, test: impl AsyncFnOnce(&CopyDatabases) -> T) -> T {
    let variable = "GYM_TEST_DATABASE_URL";
    let source_name = format!("gym_pg_test_copy_{test_name}_source");
    let target_name = format!("gym_pg_test_copy_{test_name}_target");
    let source_database = ScratchDatabase::new(variable, &source_name).await.unwrap();
    let target_database = ScratchDatabase::new(variable, &target_name).await.unwrap();

    let lent = source_database.lend(async |source| {
        let lent = target_database.lend(async |target| {
            let databases = CopyDatabases {
                source: source.clone(),
                target: target.clone(),
            };

            let schema = include_str!("../../../../../../backend/db/schema.sql");
            let old_tables = include_str!("../../../../../../backend/db/old_products.sql");
            let rows = include_str!("../../fixture/source.sql");
            for sql in [schema, old_tables, rows] {
                databases.change_source(sql).await;
            }

            let registry = Arc::clone(GymBinding::new().unwrap().registry());
            let pool = PgPoolOptions::new().max_connections(1);
            let store = PgStore::new(target.clone(), pool, registry);
            migrate(store.pool()).await.unwrap();
            MIGRATOR.run(store.pool()).await.unwrap();
            store.create().await.unwrap();
            store.pool().close().await;

            test(&databases).await
        });
        lent.await.unwrap()
    });
    lent.await.unwrap()
}

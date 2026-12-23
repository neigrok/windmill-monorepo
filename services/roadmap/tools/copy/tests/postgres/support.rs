use std::path::PathBuf;
use std::process;
use std::sync::Arc;
use std::{env, fs};

use binding::binding::RoadmapBinding;
use copy::copy::CopyRoadmap;
use copy::report::CopyReport;
use copy::source::SourceDatabase;
use domain::addresses::AppOrigin;
use serde_json::Value;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{AssertSqlSafe, Connection, Executor, PgConnection};
use storage::activity::PgActivity;
use storage::forks::PgForks;
use storage::listings::PgListings;
use storage::schema::MIGRATOR;
use sync_conformance::scratch_database::ScratchDatabase;
use sync_core::clock::EpochMs;
use sync_postgres::migrate::migrate;
use sync_postgres::store::PgStore;
use sync_server::ports::store::{ScopeState, Store, TableWrite};

// The fixture's C++ database and an empty target migrated as the service starts it, each the test's own.
pub struct CopyDatabases {
    source: PgConnectOptions,
    target: PgConnectOptions,
}

impl CopyDatabases {
    // A session on the source, for a test that spoils it before the copy reads it.
    pub async fn source_connection(&self) -> PgConnection {
        PgConnection::connect_with(&self.source).await.unwrap()
    }

    pub fn target(&self) -> PgStore {
        let registry = Arc::clone(RoadmapBinding::new().unwrap().registry());
        PgStore::new(
            self.target.clone(),
            PgPoolOptions::new().max_connections(1),
            registry,
        )
    }

    // What the target holds: its scopes, and the rows of roadmap's activity, forks and listings.
    pub async fn held(&self) -> (usize, u64, u64, u64) {
        let target = self.target();
        let scopes = target.read().await.unwrap().find_all().await.unwrap().scopes().len();
        let mut connection = target.pool().acquire().await.unwrap();

        (
            scopes,
            PgActivity::new().count(&mut connection).await.unwrap(),
            PgForks::new().count(&mut connection).await.unwrap(),
            PgListings::new().count(&mut connection).await.unwrap(),
        )
    }

    // Each dead head the target holds, by key, with the time it died.
    pub async fn dead_heads(&self) -> Vec<(String, u64)> {
        let written = self.target().read().await.unwrap().find_all().await.unwrap();

        let dead = written.scopes().iter().filter_map(|(key, head)| match head.state() {
            ScopeState::Dead { at } => Some((key.as_str().to_owned(), at.get())),
            ScopeState::Alive | ScopeState::Purged { .. } => None,
        });
        dead.collect()
    }

    // When each superseded text the target holds was replaced.
    pub async fn replaced_at(&self) -> Vec<u64> {
        let written = self.target().read().await.unwrap().find_all().await.unwrap();

        let replaced = written.revisions().values().filter_map(|write| match write {
            TableWrite::Put(revision) => Some(revision.archived_at().get()),
            TableWrite::Delete => None,
        });
        replaced.collect()
    }

    // Each dead scope the source holds, by key, with the time the C++ server dated its death, read with no copy code.
    pub async fn source_dead_heads(&self) -> Vec<(String, u64)> {
        let mut source = self.source_connection().await;
        let dead: Vec<(String, i64)> = sqlx::query_as(
            "select key, dead_at from sync_scopes where state = 'dead' order by key collate \"C\"",
        )
        .fetch_all(&mut source)
        .await
        .unwrap();
        source.close().await.unwrap();

        dead.into_iter().map(|(key, at)| (key, at.cast_unsigned())).collect()
    }

    // The fixture's C++ answers copied to a directory of the test's own, with one file's answers replaced.
    pub fn answers_with(&self, test_name: &str, file: &str, answers: &Value) -> PathBuf {
        let directory = env::temp_dir().join(format!("roadmap-copy-{test_name}-{}", process::id()));
        fs::create_dir_all(&directory).unwrap();
        for entry in fs::read_dir(self.fixture()).unwrap() {
            let path = entry.unwrap().path();
            fs::copy(&path, directory.join(path.file_name().unwrap())).unwrap();
        }
        fs::write(directory.join(file), answers.to_string()).unwrap();

        directory
    }

    // The fixture's directory, which holds the C++ answers beside the source's rows.
    pub fn fixture(&self) -> PathBuf {
        PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/fixture"))
    }

    // The copy as the tool runs it, with the fixture's answers, a day after the fixture was made.
    pub fn copy(&self) -> CopyRoadmap {
        self.copy_with_answers(self.fixture())
    }

    // The copy as the tool runs it, with the C++ answers of the directory given.
    pub fn copy_with_answers(&self, answers: PathBuf) -> CopyRoadmap {
        CopyRoadmap::new(
            SourceDatabase::new(self.source.clone()).unwrap(),
            self.target.clone(),
            RoadmapBinding::new().unwrap(),
            answers,
            AppOrigin::new("http://localhost:5173"),
            EpochMs::new(1_797_700_000_000).unwrap(),
        )
    }
}

// Both databases created for one test, dropped after it whether it passes or not.
pub async fn with_databases<T>(test_name: &str, test: impl AsyncFnOnce(&CopyDatabases) -> T) -> T {
    let variable = "ROADMAP_TEST_DATABASE_URL";
    let source_name = format!("roadmap_pg_test_copy_{test_name}_source");
    let target_name = format!("roadmap_pg_test_copy_{test_name}_target");
    let source_database = ScratchDatabase::new(variable, &source_name).await.unwrap();

    source_database
        .lend(async |source_options| {
            let target_database = ScratchDatabase::new(variable, &target_name).await.unwrap();

            target_database
                .lend(async |target_options| {
                    let databases = CopyDatabases {
                        source: source_options.clone(),
                        target: target_options.clone(),
                    };

                    let schema = include_str!("../../../../../../backend/db/schema.sql");
                    let old_tables = include_str!("../../../../../../backend/db/old_products.sql");
                    let rows = include_str!("../../fixture/source.sql");
                    let mut source = databases.source_connection().await;
                    source.execute(AssertSqlSafe(schema)).await.unwrap();
                    source.execute(AssertSqlSafe(old_tables)).await.unwrap();
                    source.execute(AssertSqlSafe(rows)).await.unwrap();
                    source.close().await.unwrap();

                    let target = databases.target();
                    migrate(target.pool()).await.unwrap();
                    MIGRATOR.run(target.pool()).await.unwrap();
                    target.create().await.unwrap();
                    target.pool().close().await;

                    test(&databases).await
                })
                .await
                .unwrap()
        })
        .await
        .unwrap()
}

// Each step's outcome as the report tells it, a stopped step with its code.
pub fn told_steps(report: &CopyReport) -> Vec<String> {
    let json = report.to_json();
    let steps = json["steps"].as_array().unwrap();
    let outcome = |step: &Value| match step.get("code") {
        Some(code) => format!("stopped {}", code.as_str().unwrap()),
        None => step["outcome"].as_str().unwrap().to_owned(),
    };

    steps.iter().map(outcome).collect()
}

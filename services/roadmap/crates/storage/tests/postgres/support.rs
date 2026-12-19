use std::env;
use std::panic::{AssertUnwindSafe, resume_unwind};
use std::path::PathBuf;
use std::process;
use std::sync::Arc;

use binding::binding::{RoadmapBinding, RoadmapElsewhere, RoadmapProjection};
use binding::commands::dispatch::{RoadmapCommands, RoadmapInverses};
use binding::rules::RoadmapRules;
use futures_util::FutureExt;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{AssertSqlSafe, Connection, Executor, PgConnection, PgPool};
use storage::activity::PgActivity;
use storage::batch::PgBatchWriter;
use storage::forks::PgForks;
use storage::schema::MIGRATOR;
use sync_conformance::corpus::{Corpus, CorpusFile};
use sync_conformance::families::admit::AdmitProduct;
use sync_conformance::names::CorpusPath;
use sync_conformance::postgres::InPostgres;
use sync_core::json::Json;
use sync_memory::errors::{StateError, StateFault};
use sync_memory::state::{KeptSection, ServerState};
use sync_server::ports::product::Binding;

// Roadmap admitting the rails vectors with its read models written to the `roadmap` schema.
pub struct ProjectedAdmission;

impl
    AdmitProduct<
        RoadmapRules,
        RoadmapCommands,
        RoadmapInverses,
        RoadmapElsewhere,
        RoadmapProjection<PgActivity, PgForks, PgBatchWriter>,
    > for ProjectedAdmission
{
    type Section = KeptSection;

    fn binding(
        &self,
    ) -> Result<
        Binding<
            RoadmapRules,
            RoadmapCommands,
            RoadmapInverses,
            RoadmapElsewhere,
            RoadmapProjection<PgActivity, PgForks, PgBatchWriter>,
        >,
        StateError,
    > {
        let binding = RoadmapBinding::new().map_err(|error| {
            StateError::new("registry", StateFault::Product(error.to_string().into()))
        })?;
        let projection = RoadmapProjection::new(
            Arc::clone(binding.codec()),
            PgActivity::new(),
            PgForks::new(),
            PgBatchWriter::tables(),
        );

        binding.into_binding(projection).map_err(|error| {
            StateError::new("registry", StateFault::Product(error.to_string().into()))
        })
    }

    fn state_left(&self, after: &ServerState<KeptSection>) -> Result<Json, StateError> {
        after.to_json()
    }
}

pub fn admit_corpus() -> CorpusFile {
    let root = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../../packages/api-contract/roadmap/sync/corpus"
    );
    Corpus::new(PathBuf::from(root)).read(&CorpusPath::new("admit.json")).unwrap()
}

// A database of the test's own with both schemas migrated, dropped after the test whether it passes or not.
pub async fn with_postgres<T>(
    test_name: &str,
    test: impl AsyncFnOnce(&InPostgres, &PgPool) -> T,
) -> T {
    let maintenance: PgConnectOptions =
        env::var("ROADMAP_TEST_DATABASE_URL").unwrap().parse().unwrap();
    let name = format!("roadmap_pg_test_{test_name}_{}", process::id());
    let mut admin = PgConnection::connect_with(&maintenance).await.unwrap();
    admin.execute(AssertSqlSafe(format!("create database {name}"))).await.unwrap();

    let outcome = AssertUnwindSafe(async {
        let options = maintenance.clone().database(&name);
        let registry = Arc::clone(RoadmapBinding::new().unwrap().registry());
        let stores = InPostgres::new(&options, registry).await.unwrap();
        let tables = PgPoolOptions::new().max_connections(4).connect_with(options).await.unwrap();
        MIGRATOR.run(&tables).await.unwrap();

        let tested = test(&stores, &tables).await;

        tables.close().await;
        stores.close().await;
        tested
    })
    .catch_unwind()
    .await;

    let drop = format!("drop database if exists {name} with (force)");
    admin.execute(AssertSqlSafe(drop)).await.unwrap();
    match outcome {
        Ok(tested) => tested,
        Err(panic) => resume_unwind(panic),
    }
}

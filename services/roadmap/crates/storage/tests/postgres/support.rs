use std::path::PathBuf;
use std::sync::Arc;

use binding::binding::{RoadmapBinding, RoadmapProjection};
use binding::commands::dispatch::{RoadmapCommands, RoadmapInverses};
use binding::rules::RoadmapRules;
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use storage::activity::PgActivity;
use storage::batch::PgBatchWriter;
use storage::closed_roadmaps::PgClosedRoadmaps;
use storage::forks::PgForks;
use storage::schema::MIGRATOR;
use sync_conformance::corpus::{Corpus, CorpusFile};
use sync_conformance::families::admit::AdmitProduct;
use sync_conformance::names::CorpusPath;
use sync_conformance::postgres::InPostgres;
use sync_conformance::scratch_database::ScratchDatabase;
use sync_core::json::Json;
use sync_memory::errors::{StateError, StateFault};
use sync_memory::state::{KeptSection, ServerState};
use sync_server::ports::product::{Binding, NothingElsewhere};

// Roadmap admitting the rails vectors with its read models written to the `roadmap` schema.
pub struct ProjectedAdmission;

impl
    AdmitProduct<
        RoadmapRules<PgClosedRoadmaps>,
        RoadmapCommands,
        RoadmapInverses,
        NothingElsewhere,
        RoadmapProjection<PgActivity, PgForks, PgBatchWriter>,
    > for ProjectedAdmission
{
    type Section = KeptSection;

    fn binding(
        &self,
    ) -> Result<
        Binding<
            RoadmapRules<PgClosedRoadmaps>,
            RoadmapCommands,
            RoadmapInverses,
            NothingElsewhere,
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

        binding.into_binding(PgClosedRoadmaps::new(), NothingElsewhere, projection).map_err(
            |error| StateError::new("registry", StateFault::Product(error.to_string().into())),
        )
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
    let name = format!("roadmap_pg_test_{test_name}");
    let database = ScratchDatabase::new("ROADMAP_TEST_DATABASE_URL", &name).await.unwrap();

    database
        .lend(async |options| {
            let registry = Arc::clone(RoadmapBinding::new().unwrap().registry());
            let stores = InPostgres::new(options, registry).await.unwrap();
            let tables = PgPoolOptions::new()
                .max_connections(4)
                .connect_with(options.clone())
                .await
                .unwrap();
            MIGRATOR.run(&tables).await.unwrap();

            let tested = test(&stores, &tables).await;

            tables.close().await;
            stores.close().await;
            tested
        })
        .await
        .unwrap()
}

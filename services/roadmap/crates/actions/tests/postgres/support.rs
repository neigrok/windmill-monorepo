use std::env;
use std::panic::{AssertUnwindSafe, resume_unwind};
use std::path::PathBuf;
use std::process;
use std::sync::Arc;

use actions::claim_listing_refresh::ClaimListingRefresh;
use actions::refresh_listing::RefreshListing;
use binding::binding::{RoadmapBinding, RoadmapElsewhere, RoadmapProjection};
use binding::commands::dispatch::{RoadmapCommands, RoadmapInverses};
use binding::rules::RoadmapRules;
use domain::time::EpochMillis;
use futures_util::FutureExt;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{AssertSqlSafe, Connection, Executor, PgConnection, PgPool};
use storage::activity::PgActivity;
use storage::batch::PgBatchWriter;
use storage::forks::PgForks;
use storage::refreshes::PgRefreshes;
use storage::schema::MIGRATOR;
use sync_conformance::corpus::{Corpus, CorpusFile};
use sync_conformance::families::admit::AdmitProduct;
use sync_conformance::names::CorpusPath;
use sync_conformance::postgres::InPostgres;
use sync_core::json::Json;
use sync_memory::errors::{StateError, StateFault};
use sync_memory::state::{KeptSection, ServerState};
use sync_postgres::store::PgStore;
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

        Ok(binding.into_binding(projection))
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

// The listing worker's two actions over a store of the test database's own.
pub struct Worker {
    claim: ClaimListingRefresh<PgStore, PgRefreshes, PgBatchWriter>,
    refresh: RefreshListing<PgStore, PgRefreshes, PgForks, PgBatchWriter>,
}

impl Worker {
    pub fn new(options: &PgConnectOptions) -> Self {
        let binding = RoadmapBinding::new().unwrap();
        let pool = PgPoolOptions::new().max_connections(4);
        let store = Arc::new(PgStore::new(
            options.clone(),
            pool,
            Arc::clone(binding.registry()),
        ));
        let claim = ClaimListingRefresh::new(
            Arc::clone(&store),
            PgRefreshes::new(),
            PgBatchWriter::tables(),
        );
        let refresh = RefreshListing::new(
            store,
            Arc::clone(binding.codec()),
            PgRefreshes::new(),
            PgForks::new(),
            PgBatchWriter::tables(),
        );

        Self { claim, refresh }
    }

    pub fn claim(&self) -> &ClaimListingRefresh<PgStore, PgRefreshes, PgBatchWriter> {
        &self.claim
    }

    pub fn refresh(&self) -> &RefreshListing<PgStore, PgRefreshes, PgForks, PgBatchWriter> {
        &self.refresh
    }

    // Claims and refreshes until no listing is stale.
    pub async fn refresh_every_stale(&self) {
        while let Some(claimed) = self.claim.run(EpochMillis::new(10_000)).await.unwrap() {
            self.refresh.run(claimed.tree()).await.unwrap();
        }
    }
}

// A database of the test's own beside ROADMAP_TEST_DATABASE_URL's, its engine schema seeded by the corpus stores and
// its `roadmap` schema migrated, dropped after the test whether it passes or not.
pub async fn with_postgres<T>(
    test_name: &str,
    test: impl AsyncFnOnce(&InPostgres, &PgPool, &PgConnectOptions) -> T,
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
        let tables =
            PgPoolOptions::new().max_connections(4).connect_with(options.clone()).await.unwrap();
        MIGRATOR.run(&tables).await.unwrap();

        let tested = test(&stores, &tables, &options).await;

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

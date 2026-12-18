use binding::binding::{RoadmapBinding, RoadmapElsewhere, RoadmapProjection};
use binding::commands::dispatch::{RoadmapCommands, RoadmapInverses};
use binding::rules::RoadmapRules;
use sync_conformance::corpus::{CorpusFile, Vector};
use sync_conformance::families::admit::{AdmitProduct, AdmitVector, admitted};
use sync_conformance::stores::CorpusStore;
use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object};
use sync_memory::errors::{StateError, StateFault};
use sync_memory::state::{KeptSection, ServerState};
use sync_server::ports::product::Binding;

// Roadmap as the admit family admits a vector: bound afresh, its state without the product section it keeps none of.
pub struct RailsAdmission;

impl
    AdmitProduct<
        RoadmapRules,
        RoadmapCommands,
        RoadmapInverses,
        RoadmapElsewhere,
        RoadmapProjection,
    > for RailsAdmission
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
            RoadmapProjection,
        >,
        StateError,
    > {
        let binding = RoadmapBinding::new().map_err(|error| {
            StateError::new("registry", StateFault::Product(error.to_string().into()))
        })?;
        Ok(binding.into_binding())
    }

    fn state_left(&self, after: &ServerState<KeptSection>) -> Result<Json, StateError> {
        let state = after.to_json()?;
        let Some(sections) = state.as_object() else {
            unreachable!("a dumped state is an object");
        };
        let held = sections.members().iter().filter(|(name, _)| &**name != "product").cloned();
        Ok(Json::Object(Object::new(held.collect())))
    }
}

// The vectors admitted over the store whose answer or state is not the one they expect, by name.
pub async fn claim<C: CorpusStore<KeptSection>>(
    file: &CorpusFile,
    vectors: &[&Vector],
    stores: &C,
) -> Vec<String> {
    let mut differing = Vec::new();
    for vector in vectors {
        let admission = AdmitVector::new(file, vector).unwrap();
        let answered = admitted(&RailsAdmission, &admission, vector, stores).await;
        if Canonical::new(&answered).as_str() != Canonical::new(vector.expect()).as_str() {
            differing.push(vector.name().as_str().to_owned());
        }
    }
    differing
}

// A database of the test's own beside ROADMAP_TEST_DATABASE_URL's, dropped after the test whether it passes or not.
#[cfg(postgres_tests)]
pub async fn with_postgres<T>(
    test_name: &str,
    test: impl AsyncFnOnce(&sync_conformance::postgres::InPostgres) -> T,
) -> T {
    use std::env;
    use std::panic::{AssertUnwindSafe, resume_unwind};
    use std::process;
    use std::sync::Arc;

    use futures_util::FutureExt;
    use sqlx::postgres::PgConnectOptions;
    use sqlx::{AssertSqlSafe, Connection, Executor, PgConnection};
    use sync_conformance::postgres::InPostgres;

    let maintenance: PgConnectOptions =
        env::var("ROADMAP_TEST_DATABASE_URL").unwrap().parse().unwrap();
    let name = format!("roadmap_pg_test_{test_name}_{}", process::id());
    let mut admin = PgConnection::connect_with(&maintenance).await.unwrap();
    admin.execute(AssertSqlSafe(format!("create database {name}"))).await.unwrap();

    let outcome = AssertUnwindSafe(async {
        let registry = Arc::clone(RoadmapBinding::new().unwrap().registry());
        let stores = InPostgres::new(&maintenance.clone().database(&name), registry).await.unwrap();
        let tested = test(&stores).await;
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

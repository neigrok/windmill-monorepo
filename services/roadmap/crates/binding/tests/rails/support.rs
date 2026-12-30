use std::sync::Arc;

use binding::binding::{RoadmapBinding, RoadmapProjection};
use binding::commands::dispatch::{RoadmapCommands, RoadmapInverses};
use binding::rules::RoadmapRules;
use domain::batch::{Batch, VersionedBatch};
use domain::closed_roadmaps::ClosedRoadmap;
use domain::deeds::ActivityRow;
use domain::errors::BatchError;
use domain::gallery::Fork;
use domain::ids::{AccountId, GestureId, TreeId, TreeSeq};
use domain::repositories::{
    ActivityRepository, BatchWriter, ClosedRoadmapRepository, ForkRepository,
};
use sync_conformance::corpus::{CorpusFile, Vector};
use sync_conformance::families::admit::{AdmitProduct, AdmitVector, admitted};
use sync_conformance::stores::CorpusStore;
use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object};
use sync_memory::errors::{StateError, StateFault};
use sync_memory::state::{KeptSection, ServerState};
use sync_server::errors::StoreFault;
use sync_server::ports::product::{Binding, NothingElsewhere};

// Roadmap as the admit family admits a vector: bound afresh, its state without the product section it keeps none of.
pub struct RailsAdmission;

impl
    AdmitProduct<
        RoadmapRules<NoTables>,
        RoadmapCommands,
        RoadmapInverses,
        NothingElsewhere,
        RoadmapProjection<NoTables, NoTables, NoTables>,
    > for RailsAdmission
{
    type Section = KeptSection;

    fn binding(
        &self,
    ) -> Result<
        Binding<
            RoadmapRules<NoTables>,
            RoadmapCommands,
            RoadmapInverses,
            NothingElsewhere,
            RoadmapProjection<NoTables, NoTables, NoTables>,
        >,
        StateError,
    > {
        let binding = RoadmapBinding::new().map_err(|error| {
            StateError::new("registry", StateFault::Product(error.to_string().into()))
        })?;
        let projection =
            RoadmapProjection::new(Arc::clone(binding.codec()), NoTables, NoTables, NoTables);

        binding.into_binding(NoTables, NothingElsewhere, projection).map_err(|error| {
            StateError::new("registry", StateFault::Product(error.to_string().into()))
        })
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

// Roadmap's read models, which no vector reads: their tables hold nothing and take every write.
pub struct NoTables;

impl<H: Send> ActivityRepository<H> for NoTables {
    type Fault = StoreFault;

    async fn find_by_gesture(
        &self,
        _handle: &mut H,
        _gesture: &GestureId,
        _trees: &[TreeId],
    ) -> Result<Vec<ActivityRow>, StoreFault> {
        Ok(Vec::new())
    }

    async fn find_latest_after(
        &self,
        _handle: &mut H,
        _tree: TreeId,
        _since: TreeSeq,
        _limit: usize,
    ) -> Result<Vec<ActivityRow>, StoreFault> {
        Ok(Vec::new())
    }
}

impl<H: Send> ClosedRoadmapRepository<H> for NoTables {
    type Fault = StoreFault;

    async fn find(
        &self,
        _handle: &mut H,
        _roots: &[TreeId],
    ) -> Result<Vec<ClosedRoadmap>, StoreFault> {
        Ok(Vec::new())
    }
}

impl<H: Send> ForkRepository<H> for NoTables {
    type Fault = StoreFault;

    async fn find(&self, _handle: &mut H, _forks: &[TreeId]) -> Result<Vec<Fork>, StoreFault> {
        Ok(Vec::new())
    }

    async fn find_by_owner(
        &self,
        _handle: &mut H,
        _owner: &AccountId,
    ) -> Result<Vec<Fork>, StoreFault> {
        Ok(Vec::new())
    }

    async fn find_by_source(
        &self,
        _handle: &mut H,
        _source: TreeId,
    ) -> Result<Vec<Fork>, StoreFault> {
        Ok(Vec::new())
    }

    async fn count_by_source(&self, _handle: &mut H, _source: TreeId) -> Result<usize, StoreFault> {
        Ok(0)
    }
}

impl<H: Send> BatchWriter<H> for NoTables {
    type Fault = StoreFault;

    async fn write(&self, _handle: &mut H, _batch: &Batch) -> Result<(), StoreFault> {
        Ok(())
    }

    async fn save(
        &self,
        _handle: &mut H,
        _batch: &VersionedBatch,
    ) -> Result<(), BatchError<StoreFault>> {
        Ok(())
    }
}

// The vectors whose whole answer is not the one they expect.
pub async fn claim<C: CorpusStore<KeptSection>>(
    file: &CorpusFile,
    vectors: &[&Vector],
    stores: &C,
) -> Vec<String> {
    let mut differing = Vec::new();
    for vector in vectors {
        let admission = AdmitVector::new(file, vector).unwrap();
        let answered = admitted(&RailsAdmission, &admission, vector, stores).await;

        let expected = Canonical::new(vector.expect());
        if Canonical::new(&answered).as_str() != expected.as_str() {
            differing.push(vector.name().as_str().to_owned());
        }
    }
    differing
}

// The JSON with the member at `path` replaced.
#[cfg(postgres_tests)]
pub fn replaced(json: &Json, path: &[&str], value: Json) -> Json {
    let (Some((name, rest)), Some(object)) = (path.split_first(), json.as_object()) else {
        return value;
    };

    let members = object.members().iter().map(|(member, held)| {
        if &**member != *name {
            return (member.clone(), held.clone());
        }
        (member.clone(), replaced(held, rest, value.clone()))
    });
    Json::Object(Object::new(members.collect()))
}

// A database of the test's own beside ROADMAP_TEST_DATABASE_URL's, dropped after the test whether it passes or not.
#[cfg(postgres_tests)]
pub async fn with_postgres<T>(
    test_name: &str,
    test: impl AsyncFnOnce(&sync_conformance::postgres::InPostgres) -> T,
) -> T {
    use std::sync::Arc;

    use sync_conformance::postgres::InPostgres;
    use sync_conformance::scratch_database::ScratchDatabase;

    let name = format!("roadmap_pg_test_{test_name}");
    let database = ScratchDatabase::new("ROADMAP_TEST_DATABASE_URL", &name).await.unwrap();

    database
        .lend(async |options| {
            let registry = Arc::clone(RoadmapBinding::new().unwrap().registry());
            let stores = InPostgres::new(options, registry).await.unwrap();

            let tested = test(&stores).await;

            stores.close().await;
            tested
        })
        .await
        .unwrap()
}

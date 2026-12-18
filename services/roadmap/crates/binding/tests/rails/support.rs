use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use binding::binding::{RoadmapBinding, RoadmapElsewhere, RoadmapProjection};
use binding::commands::dispatch::{RoadmapCommands, RoadmapInverses};
use binding::rules::RoadmapRules;
use domain::batch::{Batch, VersionedBatch};
use domain::deeds::ActivityRow;
use domain::errors::BatchError;
use domain::gallery::Fork;
use domain::ids::{AccountId, GestureId, TreeId};
use domain::repositories::{ActivityRepository, BatchWriter, ForkRepository};
use sync_conformance::corpus::{CorpusFile, Vector};
use sync_conformance::families::admit::{AdmitProduct, AdmitVector, admitted};
use sync_conformance::stores::CorpusStore;
use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object};
use sync_memory::errors::{StateError, StateFault};
use sync_memory::state::{KeptSection, ServerState};
use sync_server::errors::StoreFault;
use sync_server::ports::product::Binding;

// Roadmap as the admit family admits a vector: bound afresh, its state without the product section it keeps none of.
pub struct RailsAdmission;

impl
    AdmitProduct<
        RoadmapRules,
        RoadmapCommands,
        RoadmapInverses,
        RoadmapElsewhere,
        RoadmapProjection<NoTables, NoTables, NoTables>,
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
            RoadmapProjection<NoTables, NoTables, NoTables>,
        >,
        StateError,
    > {
        let binding = RoadmapBinding::new().map_err(|error| {
            StateError::new("registry", StateFault::Product(error.to_string().into()))
        })?;
        let projection =
            RoadmapProjection::new(Arc::clone(binding.codec()), NoTables, NoTables, NoTables);

        Ok(binding.into_binding(projection))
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

// The vectors whose whole answer, less exactly the receipt entries listed for them, is not the one they expect.
pub async fn claim<C: CorpusStore<KeptSection>>(
    file: &CorpusFile,
    vectors: &[&Vector],
    listed: &BTreeMap<String, Vec<Json>>,
    stores: &C,
) -> Vec<String> {
    let mut differing = Vec::new();
    for vector in vectors {
        let admission = AdmitVector::new(file, vector).unwrap();
        let answered = admitted(&RailsAdmission, &admission, vector, stores).await;

        let claimed = match listed.get(vector.name().as_str()) {
            Some(entries) => without_receipts(&answered, entries),
            None => Some(answered),
        };
        let expected = Canonical::new(vector.expect());
        if claimed.is_none_or(|claimed| Canonical::new(&claimed).as_str() != expected.as_str()) {
            differing.push(vector.name().as_str().to_owned());
        }
    }

    let met: BTreeSet<&str> = vectors.iter().map(|vector| vector.name().as_str()).collect();
    let unmet = listed.keys().filter(|name| !met.contains(name.as_str()));
    differing.extend(unmet.map(|name| format!("{name}: listed, but no such vector")));
    differing
}

// The answer with these entries taken out of its receipt, or none where its receipt lacks one of them.
fn without_receipts(answered: &Json, entries: &[Json]) -> Option<Json> {
    let path = ["result", "detail", "windmillKit", "effects"];
    let effects = path.iter().try_fold(answered, |json, name| json.get(name))?.as_array()?;

    let kept: Vec<Json> =
        effects.iter().filter(|effect| !entries.contains(effect)).cloned().collect();
    if kept.len() + entries.len() != effects.len() {
        return None;
    }
    Some(replaced(answered, &path, Json::Array(kept.into())))
}

// The JSON with the member at `path` replaced.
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

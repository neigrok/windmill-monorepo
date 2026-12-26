use std::sync::Arc;

use binding::binding::{BoundGym, GymBinding, GymElsewhere, GymTables};
use binding::commands::dispatch::GymCommands;
use binding::log_tables::{SetTable, WorkoutTable};
use binding::projection::GymProjection;
use binding::receipts::ReceiptTable;
use binding::rules::GymRules;
use binding::share_tables::LogShareTable;
use product_gym::ids::MovementId;
use product_gym::movement::{Equipment, LoadCount, Pattern, SeedMovement, Seeds, Step};
use product_gym::values::Name;
use sync_conformance::corpus::{CorpusFile, Vector};
use sync_conformance::families::admit::{AdmitProduct, AdmitVector, admitted};
use sync_conformance::stores::CorpusStore;
use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object};
use sync_memory::errors::{StateError, StateFault};
use sync_memory::state::{ProductSection, ServerState, StateObject};
use sync_server::ports::inverse::NoInverses;
use sync_server::ports::store::Store;

use crate::section::GymSection;

// Gym as the admit family admits a vector: bound afresh over a store's tables, with the seeds the vectors name.
pub struct GymAdmission<F> {
    seeds: Json,
    tables: F,
}

impl<F> GymAdmission<F> {
    pub fn new(seeds: &Json, tables: F) -> Self {
        Self {
            seeds: seeds.clone(),
            tables,
        }
    }

    // A vector's seeds name no pattern and no step, which no rule reads.
    pub fn seeds(&self) -> Seeds {
        let listed = self.seeds.as_object().unwrap().members().iter();
        let seeds = listed.map(|(id, seed)| {
            let equipment = seed.get("equipment").and_then(Json::as_str).unwrap();
            let load_count = seed.get("loadCount").and_then(Json::as_number);
            SeedMovement::new(
                MovementId::new(id).unwrap(),
                Name::new(seed.get("name").and_then(Json::as_str).unwrap()),
                Pattern::Squat,
                Equipment::all().into_iter().find(|known| known.name() == equipment).unwrap(),
                Step::new(2.5).unwrap(),
                load_count.map(|count| LoadCount::new(count.safe_integer().unwrap()).unwrap()),
            )
        });
        Seeds::new(seeds.collect())
    }

    pub fn unbound(error: impl ToString) -> StateError {
        StateError::new("registry", StateFault::Product(error.to_string().into()))
    }

    // A state's receipts by the digests the service keeps of them, so both sides are written alike.
    pub fn digested(state: &Json) -> Json {
        let Some(sections) = state.as_object() else {
            return state.clone();
        };
        let digested = sections.members().iter().filter_map(|(name, held)| {
            if &**name != "product" {
                return Some((name.clone(), held.clone()));
            }
            let section = StateObject::new("state.product", held).unwrap();
            let registry = GymSection::binding().registry();
            let held = GymSection::seeded(section, registry, &[]).unwrap();
            let compared = held.compared();
            let is_empty = compared.as_object().is_none_or(|section| section.members().is_empty());
            (!is_empty).then(|| (name.clone(), compared))
        });
        Json::Object(Object::new(digested.collect()))
    }
}

impl<W, S, C, G, F: Fn() -> GymTables<W, S, C, G>>
    AdmitProduct<GymRules, GymCommands<W, C>, NoInverses, GymElsewhere, GymProjection<W, S, C, G>>
    for GymAdmission<F>
{
    type Section = GymSection;

    fn binding(&self) -> Result<BoundGym<W, S, C, G>, StateError> {
        let binding = GymBinding::with_seeds(self.seeds()).map_err(Self::unbound)?;
        binding.into_binding((self.tables)()).map_err(Self::unbound)
    }

    // The log's tables hold what the rows left would have them hold, or the state is an error.
    fn state_left(&self, after: &ServerState<GymSection>) -> Result<Json, StateError> {
        let state = after.to_json()?;

        let registry = Arc::clone(after.store().registry());
        let rebuilt = ServerState::<GymSection>::seeded(&state, registry)?.store().snapshot()?;
        let held = after.store().snapshot()?;
        if rebuilt.product() != held.product() {
            let reason = format!("holds {:?}, not {:?}", held.product(), rebuilt.product());
            return Err(StateError::new(
                "state.product",
                StateFault::Product(reason.into()),
            ));
        }
        Ok(Self::digested(&state))
    }
}

// The vectors whose whole answer is not the one they expect, each with both answers.
pub async fn claim<C, W, S, R, G, F>(
    file: &CorpusFile,
    vectors: &[&Vector],
    stores: &C,
    tables: F,
) -> Vec<String>
where
    C: CorpusStore<GymSection>,
    F: Fn() -> GymTables<W, S, R, G>,
    W: WorkoutTable<<C::Store as Store>::ProductStorage>,
    S: SetTable<<C::Store as Store>::ProductStorage>,
    R: ReceiptTable<<C::Store as Store>::ProductStorage>,
    G: LogShareTable<<C::Store as Store>::ProductStorage>,
{
    let Some(first) = vectors.first() else {
        return Vec::new();
    };
    let product = first.input().get("state").and_then(|state| state.get("product")).unwrap();
    let admission = GymAdmission::new(product.get("seeds").unwrap(), tables);

    let mut differing = Vec::new();
    for vector in vectors {
        let admit = AdmitVector::new(file, vector).unwrap();
        let answered = admitted(&admission, &admit, vector, stores).await;

        let expected = vector.expect().as_object().unwrap().members().iter();
        let expected = expected.map(|(name, held)| match &**name {
            "state" => (name.clone(), GymAdmission::<F>::digested(held)),
            _ => (name.clone(), held.clone()),
        });
        let expected = Json::Object(Object::new(expected.collect()));

        let expected = Canonical::new(&expected);
        let answered = Canonical::new(&answered);
        if answered.as_str() != expected.as_str() {
            differing.push(format!(
                "{}\n  answered {}\n  expected {}",
                vector.name().as_str(),
                answered.as_str(),
                expected.as_str()
            ));
        }
    }
    differing
}

use std::collections::BTreeMap;
use std::sync::Arc;

use sync_core::clock::EpochMs;
use sync_core::declarations::registry::Registry;
use sync_core::id::{AccountId, ReplicaId};
use sync_core::json::{Json, Object};
use sync_core::limits::ByteCount;
use sync_core::number::Number;
use sync_core::seq::IntentNumber;
use sync_memory::errors::{StateError, StateFault};
use sync_memory::state::ServerState;
use sync_probe::binding::ProbeBinding;
use sync_probe::commands::dispatch::{ProbeCommands, ProbeInverses};
use sync_probe::elsewhere::ProbeElsewhere;
use sync_probe::errors::ProbeError;
use sync_probe::memory::MemoryProbeTables;
use sync_probe::projection::ProbeProjection;
use sync_probe::rules::ProbeRules;
use sync_probe::tables::ProbeTables;
use sync_server::admission::bounds::Bounds;
use sync_server::admission::result::{Admitted, IntentResult};
use sync_server::errors::AdmitError;
use sync_server::ports::product::{Binding, Origin};
use sync_server::ports::store::Store;
use sync_server::refusal::RefusalCode;

use crate::corpus::{CorpusFile, Vector};
use crate::errors::CorpusError;
use crate::families::corpus_engine::CorpusEngine;
use crate::families::effect_plan::{EffectPlan, PlannedCommands, PlannedInverses, PlannedRules};
use crate::families::sent::{SentIntent, Unanswered};
use crate::probe::load_probe_registry;
use crate::stores::CorpusStore;

// `admit/*.json`: the intent admitted over its seeded state, as `{result, state}` or `{fault, state}`.
pub async fn admission<C>(
    file: &CorpusFile,
    vector: &Vector,
    stores: &C,
) -> Result<Json, CorpusError>
where
    C: CorpusStore<MemoryProbeTables, Store: Store<ProductStorage: ProbeTables>>,
{
    let admission = AdmitVector::new(file, vector)?;
    let engine = match admission.engine(stores).await {
        Ok(engine) => engine,
        Err(error) => return Ok(Json::String(format!("refused: {error}").into())),
    };

    let admitted = admission.sent().admit(engine.engine()).await;
    let refused = match &admitted {
        Ok(Admitted::Answered(IntentResult::Refused(_))) => true,
        Err(Unanswered::Replica(AdmitError::Faulted { .. })) => true,
        Ok(_) | Err(_) => false,
    };
    let after = engine.state(engine.clock_after(vector, refused)).await;
    let state = match after.and_then(|after| admission.state_left(&after)) {
        Ok(state) => state,
        Err(error) => return Ok(Json::String(format!("refused: {error}").into())),
    };

    let answer = BTreeMap::from([AdmitVector::answer(&admitted), (Box::from("state"), state)]);
    Ok(Json::Object(Object::new(answer)))
}

// One admit vector as the engine takes it: caller, origin, intent, time, bounds and effect plan.
pub struct AdmitVector<'v> {
    caller: AccountId,
    origin: Origin,
    intent: &'v Json,
    state: &'v Json,
    server_now: EpochMs,
    bounds: Bounds,
    registry: Arc<Registry>,
    plan: Arc<EffectPlan>,
}

impl<'v> AdmitVector<'v> {
    // `origin` is `{kind: 'replica', account, replica, n}` or `{kind: 'server', account}`.
    pub fn new(file: &CorpusFile, vector: &'v Vector) -> Result<Self, CorpusError> {
        let input = vector.input();
        let origin = input.get("origin");
        let member = |name: &str| origin.and_then(|origin| origin.get(name));

        let account = member("account").and_then(Json::as_str);
        let Some(caller) = account.and_then(|account| AccountId::new(account).ok()) else {
            return Err(file.malformed(vector, "origin.account is no account id"));
        };
        let origin = match member("kind").and_then(Json::as_str) {
            Some("server") => Origin::Server { request: None },
            Some("replica") => {
                let replica = member("replica").and_then(Json::as_str);
                let Some(replica) = replica.and_then(|replica| ReplicaId::new(replica).ok()) else {
                    return Err(file.malformed(vector, "origin.replica is no replica id"));
                };
                let Some(n) = member("n").and_then(IntentNumber::parse) else {
                    return Err(file.malformed(vector, "origin.n is no intent number"));
                };
                Origin::Replica { replica, n }
            }
            Some(_) | None => {
                return Err(file.malformed(vector, "origin.kind is neither replica nor server"));
            }
        };

        let Some(intent) = input.get("intent") else {
            return Err(file.malformed(vector, "input has no intent"));
        };
        let Some(state) = input.get("state") else {
            return Err(file.malformed(vector, "input has no state"));
        };
        let Some(server_now) = input.get("serverNow").and_then(EpochMs::parse) else {
            return Err(file.malformed(vector, "serverNow is not a safe count"));
        };

        let mut bounds = Bounds::new();
        let limits = input.get("limits").and_then(Json::as_object);
        for (name, limit) in limits.map_or(&[][..], Object::members) {
            let bytes = limit.as_number().and_then(Number::safe_count);
            let Some(bytes) = bytes.and_then(|bytes| usize::try_from(bytes).ok()) else {
                return Err(file.malformed(vector, "limits holds no byte count"));
            };
            let bytes = ByteCount::new(bytes);
            bounds = match &**name {
                "MAX_RECORD_BYTES" => bounds.shrink_record(bytes),
                "EFFECT_MAX_BYTES" => bounds.shrink_effects(bytes),
                "RECEIPT_MAX_BYTES" => bounds.shrink_receipt(bytes),
                "SCOPED_RESPONSE_MAX_BYTES" => bounds.shrink_scoped_response(bytes),
                _ => return Err(file.malformed(vector, "limits names no bound of an admission")),
            };
        }

        let registry = Arc::new(load_probe_registry()?);
        let plan = EffectPlan::new(input.get("effectPlan"), &registry);
        let plan = plan.map_err(|reason| file.malformed(vector, reason))?;

        Ok(Self {
            caller,
            origin,
            intent,
            state,
            server_now,
            bounds,
            registry,
            plan: Arc::new(plan),
        })
    }

    pub fn server_now(&self) -> EpochMs {
        self.server_now
    }

    pub fn sent(&self) -> SentIntent<'_> {
        SentIntent::new(&self.caller, &self.origin, self.intent)
    }

    // The probe's engine over the vector's state, with its plan beside the probe's own rules.
    pub async fn engine<'c, C>(
        &self,
        stores: &'c C,
    ) -> Result<CorpusEngine<'c, C, PlannedRules, PlannedCommands, PlannedInverses>, StateError>
    where
        C: CorpusStore<MemoryProbeTables>,
    {
        let unbound = |error: ProbeError| {
            let reason = error.to_string().into();
            StateError::new("registry", StateFault::Product(reason))
        };
        let registry = &self.registry;
        let rules = ProbeRules::new(registry).map_err(unbound)?;
        let commands = ProbeCommands::new(registry).map_err(unbound)?;
        let inverses = ProbeInverses::new(registry).map_err(unbound)?;
        let binding = Binding::new(
            Arc::clone(registry),
            PlannedRules::new(rules, Arc::clone(&self.plan)),
            PlannedCommands::new(commands, Arc::clone(&self.plan)),
            PlannedInverses::new(inverses, Arc::clone(&self.plan)),
            ProbeElsewhere::new(),
            ProbeProjection::new(registry).map_err(unbound)?,
            ProbeBinding::REVISIONS_KEPT,
        );

        let engine = CorpusEngine::new(stores, self.state, binding, self.server_now).await?;
        Ok(engine.with_bounds(self.bounds))
    }

    // A vector expects a technical fault as `{fault: true}`: the server's `internal`, or a replica's first.
    pub fn answer(admitted: &Result<Admitted, Unanswered>) -> (Box<str>, Json) {
        match admitted {
            Err(Unanswered::Replica(AdmitError::Faulted { .. })) => {
                (Box::from("fault"), Json::Bool(true))
            }
            Ok(Admitted::Answered(IntentResult::Refused(refusal)))
                if *refusal.code() == RefusalCode::Internal =>
            {
                (Box::from("fault"), Json::Bool(true))
            }
            Ok(admitted) => (Box::from("result"), admitted.to_json()),
            Err(unanswered) => {
                let error = Json::String(format!("error: {unanswered}").into());
                (Box::from("result"), error)
            }
        }
    }

    // The state as the vector writes it: push bookkeeping as it came, and no finding its rows project.
    pub fn state_left(&self, after: &ServerState<MemoryProbeTables>) -> Result<Json, StateError> {
        let state = after.to_json()?;

        let projected =
            ServerState::<MemoryProbeTables>::seeded(&state, Arc::clone(&self.registry));
        let projected = projected?.store().snapshot()?;
        if projected.product() != after.store().snapshot()?.product() {
            let reason = Box::from("its findings are not those its rows project");
            return Err(StateError::new(
                "state.product",
                StateFault::Product(reason),
            ));
        }

        let Some(sections) = state.as_object() else {
            unreachable!("a dumped state is an object");
        };
        let mut sections: BTreeMap<Box<str>, Json> = sections
            .members()
            .iter()
            .filter(|(name, _)| !matches!(&**name, "replicas" | "results"))
            .cloned()
            .collect();
        for name in ["replicas", "results"] {
            if let Some(section) = self.state.get(name) {
                sections.insert(Box::from(name), section.clone());
            }
        }
        Ok(Json::Object(Object::new(sections)))
    }
}

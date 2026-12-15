use std::collections::BTreeMap;
use std::future::Future;
use std::pin::pin;
use std::sync::Arc;
use std::task::{Context, Poll, Waker};

use sync_core::clock::{EpochMs, ServerClock};
use sync_core::id::{AccountId, ReplicaId, RequestId};
use sync_core::json::{Json, Object};
use sync_core::limits::ByteCount;
use sync_core::number::Number;
use sync_core::seq::IntentNumber;
use sync_memory::clock::{MemoryClock, MemoryEntropy};
use sync_memory::publisher::MemoryPublisher;
use sync_memory::state::ServerState;
use sync_memory::store::MemoryStore;
use sync_probe::binding::ProbeBinding;
use sync_probe::commands::ProbeCommands;
use sync_probe::elsewhere::ProbeElsewhere;
use sync_probe::memory::MemoryProbeTables;
use sync_probe::projection::ProbeProjection;
use sync_probe::rules::ProbeRules;
use sync_server::admission::result::{Admitted, IntentResult};
use sync_server::engine::Engine;
use sync_server::ports::call::{FixedIntent, InOrder};
use sync_server::ports::product::{Binding, Origin};
use sync_server::runtimes::InlineRuntime;

use crate::corpus::{CorpusFile, Vector};
use crate::errors::CorpusError;
use crate::families::effect_plan::{EffectPlan, PlannedRules};
use crate::names::EntryName;

// `admit/*.json`: the vector's intent admitted over its seeded memory store, as `{result, state}`.
pub fn admissions(file: &CorpusFile) -> Result<Vec<(EntryName, Json)>, CorpusError> {
    let mut answers = Vec::new();

    for vector in file.vectors()? {
        let admission = AdmitVector::new(file, vector)?;
        let answer = admission.answer(file, vector)?;
        answers.push((vector.name().clone(), answer));
    }

    Ok(answers)
}

// One admit vector as the engine takes it: caller, origin, intent, time, bound and effect plan.
pub struct AdmitVector<'v> {
    caller: AccountId,
    origin: Origin,
    intent: &'v Json,
    state: &'v Json,
    server_now: EpochMs,
    record_bound: Option<ByteCount>,
    plan: Option<&'v Json>,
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

        let limits = input.get("limits");
        let record_bound = limits.and_then(|limits| limits.get("MAX_RECORD_BYTES"));
        let record_bound = record_bound.and_then(Json::as_number).and_then(Number::safe_count);
        let record_bound = record_bound.and_then(|bound| usize::try_from(bound).ok());

        Ok(Self {
            caller,
            origin,
            intent,
            state,
            server_now,
            record_bound: record_bound.map(ByteCount::new),
            plan: input.get("effectPlan"),
        })
    }

    // `{result, state}`, its replicas and results as the vector had them: push bookkeeping is elsewhere.
    pub fn answer(&self, file: &CorpusFile, vector: &Vector) -> Result<Json, CorpusError> {
        let probe = ProbeBinding::new();
        let probe = probe.map_err(|_| file.malformed(vector, "the probe does not bind"))?;
        let registry = Arc::clone(probe.registry());
        let rules = ProbeRules::new(&registry);
        let rules = rules.map_err(|_| file.malformed(vector, "the probe's rules do not bind"))?;
        let commands = ProbeCommands::new(&registry);
        let commands =
            commands.map_err(|_| file.malformed(vector, "the probe's commands do not bind"))?;
        let plan = EffectPlan::new(self.plan, &registry);
        let plan = plan.map_err(|reason| file.malformed(vector, reason))?;
        let binding = Binding::new(
            Arc::clone(&registry),
            PlannedRules::new(rules, plan),
            commands,
            ProbeElsewhere::new(),
            ProbeProjection::new(),
            ProbeBinding::REVISIONS_KEPT,
        );

        let seeded = ServerState::<MemoryProbeTables>::seeded(self.state, Arc::clone(&registry));
        let seeded = match seeded {
            Ok(seeded) => seeded,
            Err(error) => return Ok(Json::String(format!("refused: {error}").into())),
        };
        let Ok(tables) = seeded.store().snapshot() else {
            return Err(file.malformed(vector, "the seeded store gives no snapshot"));
        };

        let wall = Arc::new(MemoryClock::new(self.server_now));
        let entropy = Arc::new(MemoryEntropy::new());
        let publisher = Arc::new(MemoryPublisher::new());
        let store = MemoryStore::new(tables);
        let clock = *seeded.clock();
        let runtime = InlineRuntime::new();
        let engine = Engine::new(store, binding, clock, wall, entropy, publisher, runtime);
        let engine = match self.record_bound {
            Some(record_bound) => engine.with_record_bound(record_bound),
            None => engine,
        };

        let mut context = Context::from_waker(Waker::noop());
        let admission = pin!(async {
            match &self.origin {
                Origin::Replica { replica, n } => {
                    let server_now = engine.clock().server_now();
                    let admitted = engine.admit(&self.caller, replica, *n, self.intent, server_now);
                    admitted.await.map_err(|error| error.to_string())
                }
                Origin::Server { request } => {
                    let request = request.as_ref().map(RequestId::as_str);
                    let admits = InOrder::new(FixedIntent::new(self.intent));
                    let called = engine.call(&self.caller, request, "admit", self.intent, &admits);
                    called.await.map_err(|error| error.to_string())
                }
            }
        });
        let Poll::Ready(admitted) = admission.poll(&mut context) else {
            unreachable!("an admission over the memory store is ready when first polled");
        };
        let result = match &admitted {
            Ok(admitted) => admitted.to_json(),
            Err(error) => Json::String(format!("error: {error}").into()),
        };

        // §10.3: a refusal need not advance the clock, so it passes at or after the expected one.
        let refused = matches!(admitted, Ok(Admitted::Answered(IntentResult::Refused(_))));
        let current = engine.clock().current();
        let expected = vector.expect().get("state").and_then(|state| state.get("clock"));
        let expected = expected.and_then(|expected| {
            let ms = expected.get("ms").and_then(Json::as_number).and_then(Number::safe_count)?;
            let counter = expected.get("counter").and_then(Json::as_number)?;
            let counter = counter.safe_count().and_then(|counter| u32::try_from(counter).ok())?;
            ServerClock::new(ms, counter).ok()
        });
        let caught_up = |expected: &ServerClock| {
            (current.ms(), current.counter()) >= (expected.ms(), expected.counter())
        };
        let clock = match expected {
            Some(expected) if refused && caught_up(&expected) => expected,
            Some(_) | None => current,
        };

        let Ok(tables) = engine.store().snapshot() else {
            return Err(file.malformed(vector, "the admitted store gives no snapshot"));
        };
        let after = ServerState::new(registry, MemoryStore::new(tables), clock);
        let dumped = match after.dump() {
            Ok(dumped) => dumped,
            Err(error) => return Ok(Json::String(format!("refused: {error}").into())),
        };
        let dumped = Json::parse(dumped.as_str().as_bytes()).map_err(|error| {
            CorpusError::AnswerNotJson {
                path: file.path().clone(),
                vector: vector.name().clone(),
                error,
            }
        })?;

        let Some(dumped) = dumped.as_object() else {
            unreachable!("a dumped state is an object");
        };
        let mut sections: BTreeMap<Box<str>, Json> = dumped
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

        let answer = BTreeMap::from([
            (Box::from("result"), result),
            (Box::from("state"), Json::Object(Object::new(sections))),
        ]);
        Ok(Json::Object(Object::new(answer)))
    }
}

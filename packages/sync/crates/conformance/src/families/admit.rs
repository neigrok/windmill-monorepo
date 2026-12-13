use std::collections::BTreeMap;
use std::future::Future;
use std::pin::pin;
use std::sync::Arc;
use std::task::{Context, Poll, Waker};

use sync_core::clock::EpochMs;
use sync_core::id::{AccountId, ReplicaId};
use sync_core::json::{Json, Object};
use sync_core::limits::ByteCount;
use sync_core::number::Number;
use sync_core::seq::IntentNumber;
use sync_memory::clock::MemoryClock;
use sync_memory::publisher::MemoryPublisher;
use sync_memory::state::ServerState;
use sync_memory::store::MemoryStore;
use sync_probe::binding::ProbeBinding;
use sync_probe::memory::MemoryProbeTables;
use sync_server::engine::Engine;
use sync_server::ports::product::Origin;
use sync_server::runtimes::InlineRuntime;

use crate::corpus::{CorpusFile, Vector};
use crate::errors::CorpusError;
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

// One admit vector as the engine takes it: who calls from where, the intent, its time and bound.
pub struct AdmitVector<'v> {
    caller: AccountId,
    origin: Origin,
    intent: &'v Json,
    state: &'v Json,
    server_now: EpochMs,
    record_bound: Option<ByteCount>,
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
        })
    }

    // `{result, state}`, its replicas and results as the vector had them: push bookkeeping is elsewhere.
    pub fn answer(&self, file: &CorpusFile, vector: &Vector) -> Result<Json, CorpusError> {
        let binding = ProbeBinding::new();
        let binding = binding.map_err(|_| file.malformed(vector, "the probe does not bind"))?;
        let binding = binding.into_binding();
        let registry = Arc::clone(binding.registry());

        let seeded = ServerState::<MemoryProbeTables>::seeded(self.state, Arc::clone(&registry));
        let seeded = match seeded {
            Ok(seeded) => seeded,
            Err(error) => return Ok(Json::String(format!("refused: {error}").into())),
        };
        let Ok(tables) = seeded.store().snapshot() else {
            return Err(file.malformed(vector, "the seeded store gives no snapshot"));
        };

        let wall = Arc::new(MemoryClock::new(self.server_now));
        let publisher = Arc::new(MemoryPublisher::new());
        let store = MemoryStore::new(tables);
        let clock = *seeded.clock();
        let engine = Engine::new(store, binding, clock, wall, publisher, InlineRuntime::new());
        let engine = match self.record_bound {
            Some(record_bound) => engine.with_record_bound(record_bound),
            None => engine,
        };

        let server_now = engine.clock().server_now();
        let mut context = Context::from_waker(Waker::noop());
        let admission = pin!(engine.admit(&self.caller, &self.origin, self.intent, server_now));
        let Poll::Ready(admitted) = admission.poll(&mut context) else {
            unreachable!("an admission over the memory store is ready when first polled");
        };
        let result = match admitted {
            Ok(admitted) => admitted.to_json(),
            Err(error) => Json::String(format!("error: {error}").into()),
        };

        let Ok(tables) = engine.store().snapshot() else {
            return Err(file.malformed(vector, "the admitted store gives no snapshot"));
        };
        let after = ServerState::new(registry, MemoryStore::new(tables), engine.clock().current());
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

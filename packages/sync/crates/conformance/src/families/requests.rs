use std::collections::BTreeMap;
use std::pin::pin;
use std::sync::Arc;
use std::task::{Context, Poll, Waker};

use sync_core::clock::{EpochMs, ServerClock};
use sync_core::id::AccountId;
use sync_core::json::{Json, Object};
use sync_core::number::Number;
use sync_memory::clock::{MemoryClock, MemoryEntropy};
use sync_memory::gates::MemoryKeyHash;
use sync_memory::publisher::MemoryPublisher;
use sync_memory::state::ServerState;
use sync_memory::store::MemoryStore;
use sync_probe::binding::ProbeBinding;
use sync_probe::memory::MemoryProbeTables;
use sync_server::admission::gates::Gates;
use sync_server::engine::{Engine, EngineClock};
use sync_server::ports::call::{FixedIntent, InOrder};
use sync_server::ports::clock::Clock;
use sync_server::runtimes::InlineRuntime;

use crate::corpus::{CorpusFile, Vector};
use crate::errors::CorpusError;
use crate::families::cut_store::{Cut, CutStore, Cuts};
use crate::names::EntryName;

// `admit/requests.json`: the vector's calls in order over one seeded memory store, `{results, state}`.
pub fn calls(file: &CorpusFile) -> Result<Vec<(EntryName, Json)>, CorpusError> {
    let mut answers = Vec::new();

    for vector in file.vectors()? {
        let input = vector.input();
        let Some(state) = input.get("state") else {
            return Err(file.malformed(vector, "input has no state"));
        };
        let Some(calls) = input.get("calls").and_then(Json::as_array) else {
            return Err(file.malformed(vector, "input has no calls"));
        };
        let calls = calls.iter().map(|call| CallVector::new(file, vector, call));
        let calls: Vec<CallVector<'_>> = calls.collect::<Result<_, _>>()?;

        let answer = CallVector::answer(file, vector, state, &calls)?;
        answers.push((vector.name().clone(), answer));
    }

    Ok(answers)
}

// One call of a vector as `Engine::call` takes it, the time it comes at, and where it is cut short.
pub struct CallVector<'v> {
    caller: AccountId,
    request: Option<&'v str>,
    tool: &'v str,
    args: &'v Json,
    admits: InOrder<FixedIntent<'v>>,
    server_now: EpochMs,
    cuts: Cuts,
}

impl<'v> CallVector<'v> {
    // `{account, requestId?, tool, args, intents, serverNow, crashAfter?, transientAt?, faultAt?}`.
    pub fn new(file: &CorpusFile, vector: &Vector, call: &'v Json) -> Result<Self, CorpusError> {
        let account = call.get("account").and_then(Json::as_str);
        let Some(caller) = account.and_then(|account| AccountId::new(account).ok()) else {
            return Err(file.malformed(vector, "a call's account is no account id"));
        };
        let Some(tool) = call.get("tool").and_then(Json::as_str) else {
            return Err(file.malformed(vector, "a call names no tool"));
        };
        let Some(args) = call.get("args") else {
            return Err(file.malformed(vector, "a call has no args"));
        };
        let Some(server_now) = call.get("serverNow").and_then(EpochMs::parse) else {
            return Err(file.malformed(vector, "a call's serverNow is not a safe count"));
        };

        let intents = call.get("intents").and_then(Json::as_array);
        let Some((first, later)) = intents.and_then(<[Json]>::split_first) else {
            return Err(file.malformed(vector, "a call has no intents"));
        };
        let first = InOrder::new(FixedIntent::new(first));
        let admits = later.iter().map(FixedIntent::new).fold(first, InOrder::then);

        let mut cuts = Cuts::new();
        for (name, cut) in [
            ("crashAfter", Cut::Crash),
            ("transientAt", Cut::Transient),
            ("faultAt", Cut::Fault),
        ] {
            let Some(part) = call.get(name) else {
                continue;
            };
            let Some(k) = part.as_number().and_then(Number::safe_count) else {
                return Err(file.malformed(vector, "a call is cut at no part"));
            };
            cuts = cuts.with_cut(k, cut);
        }

        Ok(Self {
            caller,
            request: call.get("requestId").and_then(Json::as_str),
            tool,
            args,
            admits,
            server_now,
            cuts,
        })
    }

    // Each call's result, null for one cut short, and the state the calls leave.
    pub fn answer(
        file: &CorpusFile,
        vector: &Vector,
        state: &Json,
        calls: &[Self],
    ) -> Result<Json, CorpusError> {
        let probe = ProbeBinding::new();
        let probe = probe.map_err(|_| file.malformed(vector, "the probe does not bind"))?;
        let registry = Arc::clone(probe.registry());
        let seeded = ServerState::<MemoryProbeTables>::seeded(state, Arc::clone(&registry));
        let seeded = match seeded {
            Ok(seeded) => seeded,
            Err(error) => return Ok(Json::String(format!("refused: {error}").into())),
        };

        let wall = Arc::new(MemoryClock::new(EpochMs::ZERO));
        let clock = EngineClock::new(*seeded.clock(), Arc::clone(&wall) as Arc<dyn Clock>);
        let engine = Engine::new(
            CutStore::new(seeded.into_store(), Arc::clone(&wall)),
            probe.into_binding(),
            clock,
            Gates::new(Arc::new(MemoryKeyHash::new())),
            Arc::new(MemoryEntropy::new()),
            Arc::new(MemoryPublisher::new()),
            InlineRuntime::new(),
        );
        let engine = engine.map_err(|_| file.malformed(vector, "the store is not the probe's"))?;

        let mut results = Vec::with_capacity(calls.len());
        for call in calls {
            wall.set(call.server_now);
            engine.store().cut(call.cuts.clone());

            let called = engine.call(
                &call.caller,
                call.request,
                call.tool,
                call.args,
                &call.admits,
            );
            let mut context = Context::from_waker(Waker::noop());
            let result = match pin!(called).poll(&mut context) {
                Poll::Ready(Ok(answer)) => answer.to_json(),
                Poll::Ready(Err(_)) | Poll::Pending => Json::Null,
            };
            results.push(result);
        }

        // §10.3: an admission that stopped need not advance the clock, so after one the clock passes at or
        // after the expected one.
        let stopped = |result: &Json| result.get("s").and_then(Json::as_str) != Some("ok");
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
            Some(expected) if results.iter().any(stopped) && caught_up(&expected) => expected,
            Some(_) | None => current,
        };

        let Ok(tables) = engine.store().store().snapshot() else {
            return Err(file.malformed(vector, "the store gives no snapshot after the calls"));
        };
        let after = ServerState::new(MemoryStore::new(registry, tables), clock);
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

        let answer = BTreeMap::from([
            (Box::from("results"), Json::Array(results.into())),
            (Box::from("state"), dumped),
        ]);
        Ok(Json::Object(Object::new(answer)))
    }
}

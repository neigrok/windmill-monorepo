use std::collections::BTreeMap;

use sync_core::clock::EpochMs;
use sync_core::id::AccountId;
use sync_core::json::{Json, Object};
use sync_core::number::Number;
use sync_probe::commands::dispatch::{ProbeCommands, ProbeInverses};
use sync_probe::memory::MemoryProbeTables;
use sync_probe::rules::ProbeRules;
use sync_probe::tables::ProbeTables;
use sync_server::ports::call::{FixedIntent, InOrder};
use sync_server::ports::store::Store;

use crate::corpus::{CorpusFile, Vector};
use crate::errors::CorpusError;
use crate::families::corpus_engine::CorpusEngine;
use crate::families::cut_store::{Cut, Cuts};
use crate::stores::CorpusStore;

// `admit/requests.json`: the calls in order over one state, the result of one cut short null.
pub async fn calls<C>(file: &CorpusFile, vector: &Vector, stores: &C) -> Result<Json, CorpusError>
where
    C: CorpusStore<MemoryProbeTables, Store: Store<ProductStorage: ProbeTables>>,
{
    let input = vector.input();
    let Some(state) = input.get("state") else {
        return Err(file.malformed(vector, "input has no state"));
    };
    let Some(calls) = input.get("calls").and_then(Json::as_array) else {
        return Err(file.malformed(vector, "input has no calls"));
    };
    let calls = calls.iter().map(|call| CallVector::new(call));
    let calls = calls.collect::<Result<Vec<CallVector<'_>>, _>>();
    let calls = calls.map_err(|reason| file.malformed(vector, reason))?;

    let engine = match CorpusEngine::probe(stores, state, EpochMs::ZERO).await {
        Ok(engine) => engine,
        Err(error) => return Ok(Json::String(format!("refused: {error}").into())),
    };
    let mut results = Vec::with_capacity(calls.len());
    for call in calls {
        results.push(call.run(&engine).await);
    }

    let stopped = |result: &Json| result.get("s").and_then(Json::as_str) != Some("ok");
    let clock = engine.clock_after(vector, results.iter().any(stopped));
    let state = match engine.state(clock).await.and_then(|after| after.to_json()) {
        Ok(state) => state,
        Err(error) => return Ok(Json::String(format!("refused: {error}").into())),
    };

    let answer = BTreeMap::from([
        (Box::from("results"), Json::Array(results.into())),
        (Box::from("state"), state),
    ]);
    Ok(Json::Object(Object::new(answer)))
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
    // `{account, requestId?, tool, args, intents, serverNow, crashAfter?, transientAt?, faultAt?}`, or what it lacks.
    pub fn new(call: &'v Json) -> Result<Self, &'static str> {
        let account = call.get("account").and_then(Json::as_str);
        let Some(caller) = account.and_then(|account| AccountId::new(account).ok()) else {
            return Err("a call's account is no account id");
        };
        let Some(tool) = call.get("tool").and_then(Json::as_str) else {
            return Err("a call names no tool");
        };
        let Some(args) = call.get("args") else {
            return Err("a call has no args");
        };
        let Some(server_now) = call.get("serverNow").and_then(EpochMs::parse) else {
            return Err("a call's serverNow is not a safe count");
        };

        let intents = call.get("intents").and_then(Json::as_array);
        let Some((first, later)) = intents.and_then(<[Json]>::split_first) else {
            return Err("a call has no intents");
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
                return Err("a call is cut at no part");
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

    // The call over an engine whose wall clock stands at its time: its answer, or null where it was cut short.
    pub async fn run<C>(
        self,
        engine: &CorpusEngine<'_, C, ProbeRules, ProbeCommands, ProbeInverses>,
    ) -> Json
    where
        C: CorpusStore<MemoryProbeTables, Store: Store<ProductStorage: ProbeTables>>,
    {
        engine.wall().set(self.server_now);

        let called = engine.engine().call(
            &self.caller,
            self.request,
            self.tool,
            self.args,
            &self.admits,
        );
        match engine.engine().store().run(self.cuts, called).await {
            Some(Ok(answer)) => answer.to_json(),
            Some(Err(_)) | None => Json::Null,
        }
    }
}

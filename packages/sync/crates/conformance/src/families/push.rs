use std::collections::BTreeMap;

use sync_core::json::{Json, Object};
use sync_core::limits::ByteCount;
use sync_core::number::Number;
use sync_probe::memory::MemoryProbeTables;
use sync_probe::tables::ProbeTables;
use sync_server::actions::push::PushLimits;
use sync_server::admission::bounds::Bounds;
use sync_server::ports::store::Store;

use crate::corpus::{CorpusFile, Vector};
use crate::errors::CorpusError;
use crate::families::cut_store::{Cut, Cuts};
use crate::families::probe_server::ProbeServer;
use crate::families::sent::SentRequest;
use crate::stores::CorpusStore;

// `push/serve.json` and `push/response-bound.json`: the vector's request pushed over its seeded state,
// `{response, state, frames}`.
pub async fn served<C>(file: &CorpusFile, vector: &Vector, stores: &C) -> Result<Json, CorpusError>
where
    C: CorpusStore<MemoryProbeTables, Store: Store<Write: ProbeTables>>,
{
    let malformed = |reason| file.malformed(vector, reason);
    let Some(state) = vector.input().get("state") else {
        return Err(malformed("input has no state"));
    };
    let sent = SentRequest::new(vector.input()).map_err(malformed)?;
    let (limits, bounds) = limits(file, vector)?;
    let cuts = cuts(file, vector)?;

    let server = match ProbeServer::new(stores, state).await {
        Ok(server) => server.with_bounds(bounds),
        Err(error) => return Ok(Json::String(format!("refused: {error}").into())),
    };
    let response = server.push(&sent, limits, cuts).await.map_err(malformed)?;
    let state = match server.state().await {
        Ok(state) => state,
        Err(error) => return Ok(Json::String(format!("refused: {error}").into())),
    };

    let answer = BTreeMap::from([
        (Box::from("response"), response),
        (Box::from("state"), state),
        (Box::from("frames"), server.live().map_err(malformed)?),
    ]);
    Ok(Json::Object(Object::new(answer)))
}

// `PUSH_MAX_INTENTS` and `PUSH_MAX_BYTES` as the vector shrinks them, and the engine's bounds with
// `PUSH_RESPONSE_MAX_BYTES` as it shrinks that, which bounds admission and the batch alike.
fn limits(file: &CorpusFile, vector: &Vector) -> Result<(PushLimits, Bounds), CorpusError> {
    let limits = vector.input().get("limits").and_then(Json::as_object);

    let mut push_limits = PushLimits::new();
    let mut bounds = Bounds::new();
    for (name, limit) in limits.map_or(&[][..], Object::members) {
        let limit = limit.as_number().and_then(Number::safe_count);
        let Some(limit) = limit.and_then(|limit| usize::try_from(limit).ok()) else {
            return Err(file.malformed(vector, "a limit is not a safe count"));
        };
        match &**name {
            "PUSH_MAX_INTENTS" => push_limits = push_limits.with_max_intents(limit),
            "PUSH_MAX_BYTES" => push_limits = push_limits.with_max_bytes(ByteCount::new(limit)),
            "PUSH_RESPONSE_MAX_BYTES" => {
                bounds = bounds.shrink_push_response(ByteCount::new(limit));
            }
            _ => return Err(file.malformed(vector, "limits names no bound of a push")),
        }
    }
    Ok((push_limits, bounds))
}

// `budget`, and `faults: [{n, kind}]`.
fn cuts(file: &CorpusFile, vector: &Vector) -> Result<Cuts, CorpusError> {
    let input = vector.input();
    let mut cuts = Cuts::new();

    if let Some(budget) = input.get("budget") {
        let Some(budget) = budget.as_number().and_then(Number::safe_count) else {
            return Err(file.malformed(vector, "budget is not a safe count"));
        };
        cuts = cuts.with_budget(budget);
    }

    let faults = input.get("faults").and_then(Json::as_array);
    for fault in faults.unwrap_or_default() {
        let n = fault.get("n").and_then(Json::as_number).and_then(Number::safe_count);
        let Some(n) = n else {
            return Err(file.malformed(vector, "a fault is at no intent number"));
        };
        let cut = match fault.get("kind").and_then(Json::as_str) {
            Some("transient") => Cut::Transient,
            Some("fault") => Cut::Fault,
            Some(_) | None => {
                return Err(file.malformed(vector, "a fault is neither transient nor a fault"));
            }
        };
        cuts = cuts.with_cut(n, cut);
    }
    Ok(cuts)
}

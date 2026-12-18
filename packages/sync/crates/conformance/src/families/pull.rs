use std::collections::BTreeMap;
use std::sync::Arc;

use sync_core::declarations::registry::Registry;
use sync_core::json::{Json, Object};
use sync_core::limits::ByteCount;
use sync_core::number::Number;
use sync_memory::state::{KeptSection, ServerState};
use sync_probe::binding::ProbeBinding;
use sync_probe::memory::MemoryProbeTables;
use sync_probe::tables::ProbeTables;
use sync_server::actions::hello::Hello;
use sync_server::actions::pull::PullLimits;
use sync_server::envelope::Received;
use sync_server::ports::store::Store;

use crate::corpus::{CorpusFile, Vector};
use crate::errors::CorpusError;
use crate::families::probe_server::ProbeServer;
use crate::families::sent::SentRequest;
use crate::families::state::StateProduct;
use crate::stores::CorpusStore;

// `pull/serve.json`: `{response}`, and `{state, live}` where one is expected or the pull left another.
pub async fn served<C>(file: &CorpusFile, vector: &Vector, stores: &C) -> Result<Json, CorpusError>
where
    C: CorpusStore<MemoryProbeTables, Store: Store<ProductStorage: ProbeTables>>,
{
    let malformed = |reason| file.malformed(vector, reason);
    let Some(state) = vector.input().get("state") else {
        return Err(malformed("input has no state"));
    };
    let sent = SentRequest::new(vector.input()).map_err(malformed)?;
    let limits = limits(file, vector)?;

    let server = match ProbeServer::new(stores, state).await {
        Ok(server) => server,
        Err(error) => return Ok(Json::String(format!("refused: {error}").into())),
    };
    let response = server.pull(&sent, limits).await.map_err(malformed)?;
    let left = match server.state().await {
        Ok(left) => left,
        Err(error) => return Ok(Json::String(format!("refused: {error}").into())),
    };

    let mut answer = BTreeMap::from([(Box::from("response"), response)]);
    if vector.expect().get("state").is_some() || left != *state {
        answer.insert(Box::from("state"), left);
        answer.insert(Box::from("live"), server.live().map_err(malformed)?);
    }
    Ok(Json::Object(Object::new(answer)))
}

// `pull/hello.json`: the vector's hello over its seeded store, under the probe at its `version` or
// the composition it names.
pub async fn greeted<C>(file: &CorpusFile, vector: &Vector, stores: &C) -> Result<Json, CorpusError>
where
    C: CorpusStore<KeptSection>,
{
    let malformed = |reason| file.malformed(vector, reason);
    let Some(state) = vector.input().get("state") else {
        return Err(malformed("input has no state"));
    };
    let sent = SentRequest::new(vector.input()).map_err(malformed)?;
    let registry = registry(file, vector)?;

    let version = registry.version().to_string();
    let seeded = ServerState::<KeptSection>::seeded(state, registry);
    let seeded = seeded.map_err(|_| malformed("the state does not seed"))?;
    let store = match stores.seed(seeded).await {
        Ok(store) => store,
        Err(error) => return Ok(Json::String(format!("refused: {error}").into())),
    };

    let credentials = sent.credentials().map_err(malformed)?;
    let headers = sent.headers();
    let received = Received::new(Some(&version), &headers, sent.body());
    let hello = Hello::new(&store, &credentials);
    let answer = hello.run(&received, sent.server_now()).await;

    let response = SentRequest::response(answer).map_err(malformed)?;
    let answer = BTreeMap::from([(Box::from("response"), response)]);
    Ok(Json::Object(Object::new(answer)))
}

// `PULL_PAGE_BYTES` and `PULL_MAX_BYTES` as the vector shrinks them.
fn limits(file: &CorpusFile, vector: &Vector) -> Result<PullLimits, CorpusError> {
    let limits = vector.input().get("limits").and_then(Json::as_object);

    let mut pull_limits = PullLimits::new();
    for (name, limit) in limits.map_or(&[][..], Object::members) {
        let limit = limit.as_number().and_then(Number::safe_count);
        let Some(limit) = limit.and_then(|limit| usize::try_from(limit).ok()) else {
            return Err(file.malformed(vector, "a limit is not a safe count"));
        };
        let limit = ByteCount::new(limit);
        pull_limits = match &**name {
            "PULL_PAGE_BYTES" => pull_limits.with_page_bytes(limit),
            "PULL_MAX_BYTES" => pull_limits.with_max_bytes(limit),
            _ => return Err(file.malformed(vector, "limits names no bound of a pull")),
        };
    }
    Ok(pull_limits)
}

// The composition the vector names, the probe, or the probe at `version` with `minVersion` raised
// to it from HELLO_COMPOSITION_SCHEMA.
fn registry(file: &CorpusFile, vector: &Vector) -> Result<Arc<Registry>, CorpusError> {
    let product = StateProduct::Probe.read_by(vector.input());
    match product.map_err(|reason| file.malformed(vector, reason))? {
        composed @ StateProduct::Composed => return composed.registry(),
        StateProduct::Probe | StateProduct::Kept(_) => {}
    }
    let Some(version) = vector.input().get("version") else {
        return StateProduct::Probe.registry();
    };
    let Some(version_number) = version.as_number().and_then(Number::safe_count) else {
        return Err(file.malformed(vector, "version is not a safe count"));
    };

    let probe = Json::parse(ProbeBinding::REGISTRY)
        .map_err(|_| file.malformed(vector, "the probe is not JSON"))?;
    let Some(members) = probe.as_object() else {
        return Err(file.malformed(vector, "the probe is not an object"));
    };
    let mut members: BTreeMap<Box<str>, Json> = members.members().iter().cloned().collect();
    members.insert("version".into(), version.clone());
    if version_number >= Registry::HELLO_COMPOSITION_SCHEMA {
        members.insert("minVersion".into(), version.clone());
    }

    let document = Json::Object(Object::new(members));
    let registry = Registry::load(&document)
        .map_err(|_| file.malformed(vector, "the probe at version does not load"))?;
    Ok(Arc::new(registry))
}

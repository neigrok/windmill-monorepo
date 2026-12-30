use sync_core::id::ScopeRef;
use sync_core::json::{Json, Object, ObjectBuilder};
use sync_replica::replica::Replica;
use sync_replica::views::view::ViewKind;

use crate::corpus::CorpusFile;
use crate::errors::{CorpusError, HostError};
use crate::names::EntryName;
use crate::probe::load_probe_registry;
use crate::replica::client_steps::{StepCall, StepHost};
use crate::replica::memory_host::MemoryHost;

// `view/drawn.json` and `view/stored.json`: `{records, visible}` of one replica's scope, and for what is stored the count under each cap of the scope's kind. A vector's replica is seeded as the one replica of a device, into a host that makes the calls themselves.
pub fn views(file: &CorpusFile, kind: ViewKind) -> Result<Vec<(EntryName, Json)>, CorpusError> {
    let replica = Replica::new(load_probe_registry()?);
    let registry = replica.registry();
    let mut answers = Vec::new();

    for vector in file.vectors()? {
        let failed = |error: HostError| CorpusError::HostFailed {
            path: file.path().clone(),
            vector: vector.name().clone(),
            error,
        };
        let input = vector.input();

        let scope = input.get("scope").and_then(Json::as_str);
        let Some(scope) = scope.and_then(|scope| ScopeRef::new(scope).ok()) else {
            return Err(file.malformed(vector, "scope names no scope"));
        };
        let Some(given) = input.get("replica") else {
            return Err(file.malformed(vector, "holds no replica"));
        };
        let Some(active) = given.get("meta").and_then(|meta| meta.get("replica")) else {
            return Err(file.malformed(vector, "the replica's meta names no replica"));
        };

        let device = ObjectBuilder::new()
            .json("active", active.clone())
            .json("replicas", Json::Array(Box::new([given.clone()])));
        let mut host = MemoryHost::new(&replica);
        host.request(&StepCall::seed_device(&device.object())).map_err(failed)?;

        let view = host.query(&StepCall::view(&scope, kind)).map_err(failed)?;
        let view = Json::parse(view.as_str().as_bytes());
        let view = view.map_err(|error| CorpusError::AnswerNotJson {
            path: file.path().clone(),
            vector: vector.name().clone(),
            error,
        })?;
        let members = view.as_object().map(Object::members).unwrap_or_default().iter();
        let answer = members.fold(ObjectBuilder::new(), |answer, (name, value)| {
            answer.json(name, value.clone())
        });

        // A cap counts the records of its type that the stored view shows.
        let answer = match kind {
            ViewKind::Drawn => answer,
            ViewKind::Stored => {
                let scope_kind = registry.scope_kind(&scope);
                let shown = view.get("visible").and_then(Json::as_array).unwrap_or_default();
                let mut counts = ObjectBuilder::new();
                for capped in registry.types() {
                    if capped.cap().is_none() || Some(capped.scope()) != scope_kind {
                        continue;
                    }

                    let of_the_type = shown.iter().filter(|name| {
                        let type_name = name.as_array().and_then(<[Json]>::first);
                        type_name.and_then(Json::as_str) == Some(capped.name())
                    });
                    counts = counts.count(capped.name(), of_the_type.count() as u64);
                }
                answer.json("capCount", counts.object())
            }
        };

        answers.push((vector.name().clone(), answer.object()));
    }

    Ok(answers)
}

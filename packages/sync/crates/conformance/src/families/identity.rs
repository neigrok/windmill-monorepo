use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use sync_core::declarations::registry::Registry;
use sync_core::id::SeededId;
use sync_core::json::{Json, Object};
use sync_core::number::Number;

use crate::corpus::CorpusFile;
use crate::errors::CorpusError;
use crate::names::EntryName;

pub const PROBE_REGISTRY: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../api-contract/sync/probe.registry.json"
);

pub fn seeded(file: &CorpusFile) -> Result<Vec<(EntryName, Json)>, CorpusError> {
    let probe_path = PathBuf::from(PROBE_REGISTRY);
    let probe_bytes = fs::read(&probe_path).map_err(|error| CorpusError::Unreadable {
        path: probe_path.clone(),
        kind: error.kind(),
    })?;
    let probe = Json::parse(&probe_bytes).map_err(|error| CorpusError::ProbeNotJson {
        path: probe_path.clone(),
        error,
    })?;
    let registry = Registry::load(&probe).map_err(|error| CorpusError::ProbeRefused {
        path: probe_path.clone(),
        error,
    })?;

    let mut answers = Vec::new();
    for vector in file.vectors()? {
        let input = vector.input();
        let operation = input.get("op").and_then(Json::as_str);
        if operation == Some("parse") {
            let id = input
                .get("id")
                .and_then(Json::as_str)
                .ok_or_else(|| file.malformed(vector, "id is not a string"))?;

            let parsed = SeededId::parse(id).map_or(Json::Null, |seeded| {
                let Ok(ordinal) = Number::new(seeded.ordinal() as f64) else {
                    unreachable!("a u64 is a finite number");
                };
                let parts = BTreeMap::from([
                    ("seed".into(), Json::String(seeded.seed().into())),
                    ("n".into(), Json::Number(ordinal)),
                ]);
                Json::Object(Object::new(parts))
            });
            let members = BTreeMap::from([("parsed".into(), parsed)]);
            answers.push((vector.name().clone(), Json::Object(Object::new(members))));
            continue;
        }
        if operation != Some("make") {
            return Err(file.malformed(vector, "op is neither make nor parse"));
        }

        let type_id =
            input.get("type").and_then(Json::as_str).and_then(|name| registry.type_id(name));
        let Some(type_id) = type_id else {
            return Err(file.malformed(vector, "type is not a type of the probe registry"));
        };
        let Some(seed) = input.get("seed").and_then(Json::as_str) else {
            return Err(file.malformed(vector, "seed is not a string"));
        };
        let ordinal = input
            .get("n")
            .and_then(Json::as_number)
            .and_then(Number::safe_integer)
            .and_then(|ordinal| u64::try_from(ordinal).ok());

        let made =
            ordinal.and_then(|ordinal| registry.type_decl(type_id).seeded_id(seed, ordinal).ok());
        let member = match made {
            Some(id) => ("id".into(), Json::String(id.to_string().into())),
            None => ("error".into(), Json::Bool(true)),
        };
        let members = BTreeMap::from([member]);
        answers.push((vector.name().clone(), Json::Object(Object::new(members))));
    }

    Ok(answers)
}

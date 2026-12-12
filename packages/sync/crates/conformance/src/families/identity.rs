use std::collections::BTreeMap;

use sync_core::id::SeededId;
use sync_core::json::{Json, Object};
use sync_core::number::Number;

use crate::corpus::CorpusFile;
use crate::errors::CorpusError;
use crate::names::EntryName;
use crate::probe::load_probe_registry;

pub fn seeded(file: &CorpusFile) -> Result<Vec<(EntryName, Json)>, CorpusError> {
    let registry = load_probe_registry()?;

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

        let declared =
            input.get("type").and_then(Json::as_str).and_then(|name| registry.type_decl(name));
        let Some(declared) = declared else {
            return Err(file.malformed(vector, "type is not a type of the probe registry"));
        };
        let Some(seed) = input.get("seed").and_then(Json::as_str) else {
            return Err(file.malformed(vector, "seed is not a string"));
        };
        let ordinal = input.get("n").and_then(Json::as_number).and_then(Number::safe_count);

        let made = ordinal.and_then(|ordinal| declared.seeded_id(seed, ordinal).ok());
        let member = match made {
            Some(id) => ("id".into(), Json::String(id.to_string().into())),
            None => ("error".into(), Json::Bool(true)),
        };
        let members = BTreeMap::from([member]);
        answers.push((vector.name().clone(), Json::Object(Object::new(members))));
    }

    Ok(answers)
}

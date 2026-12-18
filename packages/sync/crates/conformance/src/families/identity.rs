use std::collections::BTreeMap;

use sync_core::id::SeededId;
use sync_core::json::{Json, Object};
use sync_core::number::Number;
use sync_core::record::{Born, LifeState};
use sync_core::stamp::Stamp;
use sync_server::admission::identity::{Op, Verdict};
use sync_server::ports::product::{IdState, Stamped, WriteStamp};
use sync_server::refusal::RefusalCode;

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

// `identity/table.json`: a delta's op for its type and the identity verdict on an id state.
pub fn table(file: &CorpusFile) -> Result<Vec<(EntryName, Json)>, CorpusError> {
    let registry = load_probe_registry()?;

    let mut answers = Vec::new();
    for vector in file.vectors()? {
        let input = vector.input();
        let type_name = input.get("type").and_then(Json::as_str);
        let Some(type_decl) = type_name.and_then(|name| registry.type_decl(name)) else {
            return Err(file.malformed(vector, "type is not a type of the probe registry"));
        };
        let Some(delta) = input.get("delta") else {
            return Err(file.malformed(vector, "input has no delta"));
        };

        let stamp = |value: Option<&Json>| -> Result<Option<Stamp>, CorpusError> {
            let Some(value) = value else {
                return Ok(None);
            };
            let text =
                value.as_str().ok_or_else(|| file.malformed(vector, "a stamp is not a string"))?;
            let stamp =
                Stamp::parse(text).map_err(|_| file.malformed(vector, "a stamp does not parse"))?;
            Ok(Some(stamp))
        };

        let born = stamp(delta.get("born"))?.map(WriteStamp::Carried);
        let life = match delta.get("life").and_then(Json::as_array) {
            Some([state, life_stamp]) => {
                let state = match state.as_str() {
                    Some("alive") => LifeState::Alive,
                    Some("dead") => LifeState::Dead,
                    Some(_) | None => {
                        return Err(file.malformed(vector, "a life is neither alive nor dead"));
                    }
                };
                let Some(life_stamp) = stamp(Some(life_stamp))? else {
                    unreachable!("a present stamp parses to a stamp");
                };
                Some(Stamped::new(state, WriteStamp::Carried(life_stamp)))
            }
            Some(_) => return Err(file.malformed(vector, "a life is not a pair")),
            None => None,
        };

        let id_state = input.get("idState");
        let stored_born = stamp(id_state.and_then(|state| state.get("born")))?.map(Born::new);
        let state = match id_state.and_then(|state| state.get("state")).and_then(Json::as_str) {
            Some("none") => IdState::None,
            Some("foreign") => IdState::Foreign,
            Some("alive") => IdState::Alive { born: stored_born },
            Some("dead") => IdState::Dead { born: stored_born },
            Some(_) | None => return Err(file.malformed(vector, "idState.state is no id state")),
        };

        let op = Op::new(type_decl, born, life.as_ref());
        let verdict = op.map(|op| Verdict::new(type_decl, op, state, born));
        let (verdict_name, code) = match &verdict {
            Some(Verdict::Apply) => ("apply", None),
            Some(Verdict::Skip) => ("ok", None),
            Some(Verdict::Refuse(code)) => ("refuse", Some(code.name())),
            None => ("refuse", Some(RefusalCode::Invalid.name())),
        };

        let mut members = BTreeMap::from([
            (
                "op".into(),
                Json::String(op.map_or("invalid", Op::name).into()),
            ),
            ("verdict".into(), Json::String(verdict_name.into())),
        ]);
        if let Some(code) = code {
            members.insert("code".into(), Json::String(code.into()));
        }
        answers.push((vector.name().clone(), Json::Object(Object::new(members))));
    }

    Ok(answers)
}

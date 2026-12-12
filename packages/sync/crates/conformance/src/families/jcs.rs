use std::collections::BTreeMap;

use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object};
use sync_core::number::Number;

use crate::corpus::CorpusFile;
use crate::errors::CorpusError;
use crate::names::VectorName;

pub fn answers(file: &CorpusFile) -> Result<Vec<(VectorName, Json)>, CorpusError> {
    let vectors = file.vectors()?;
    let mut answers = Vec::new();

    for vector in vectors {
        let malformed = |reason| CorpusError::MalformedInput {
            path: file.path().clone(),
            vector: vector.name().clone(),
            reason,
        };

        let input = vector.input();
        let encoded = match (input.get("bits"), input.get("json")) {
            (Some(bits), None) => {
                let bits = bits
                    .as_str()
                    .filter(|hex| hex.len() == 16)
                    .and_then(|hex| u64::from_str_radix(hex, 16).ok())
                    .ok_or_else(|| malformed("bits are not 16 hex digits"))?;
                let double = f64::from_bits(bits);
                Number::new(double).ok().map(|number| Canonical::new(&Json::Number(number)))
            }
            (None, Some(json)) => {
                let text = json.as_str().ok_or_else(|| malformed("json is not a string"))?;
                Json::parse(text.as_bytes()).ok().map(|value| Canonical::new(&value))
            }
            (Some(_), Some(_)) => return Err(malformed("the input holds both bits and json")),
            (None, None) => return Err(malformed("the input holds neither bits nor json")),
        };

        let member = match encoded {
            Some(canonical) => ("jcs".into(), Json::String(canonical.as_str().into())),
            None => ("error".into(), Json::Bool(true)),
        };

        let members = BTreeMap::from([member]);
        let answer = Json::Object(Object::new(members));
        answers.push((vector.name().clone(), answer));
    }

    Ok(answers)
}

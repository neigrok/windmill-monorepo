use std::collections::BTreeMap;

use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object};
use sync_core::number::Number;

use crate::corpus::{CorpusError, CorpusFile};

pub fn answers(file: &CorpusFile) -> Result<Vec<(&str, Json)>, CorpusError> {
    let mut answers = Vec::new();

    for vector in file.vectors()? {
        let malformed = |reason| CorpusError::MalformedInput {
            path: file.path().into(),
            vector: vector.name().into(),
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
                let number = Number::new(f64::from_bits(bits));
                number.ok().map(|number| Canonical::new(&Json::Number(number)))
            }
            (None, Some(json)) => {
                let text = json.as_str().ok_or_else(|| malformed("json is not a string"))?;
                let value = Json::parse(text.as_bytes());
                value.ok().map(|value| Canonical::new(&value))
            }
            (Some(_), Some(_)) | (None, None) => {
                return Err(malformed(
                    "the input holds neither or both of bits and json",
                ));
            }
        };

        let member = match encoded {
            Some(canonical) => {
                let text = String::from_utf8_lossy(canonical.as_bytes());
                ("jcs".into(), Json::String(text.into()))
            }
            None => ("error".into(), Json::Bool(true)),
        };
        let answer = Object::new(BTreeMap::from([member]));
        answers.push((vector.name(), Json::Object(answer)));
    }

    Ok(answers)
}

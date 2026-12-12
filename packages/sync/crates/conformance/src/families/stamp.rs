use std::cmp::Ordering;
use std::collections::BTreeMap;

use sync_core::json::{Json, Object};
use sync_core::number::Number;
use sync_core::stamp::Stamp;

use crate::corpus::CorpusFile;
use crate::errors::CorpusError;
use crate::names::EntryName;

pub fn codec(file: &CorpusFile) -> Result<Vec<(EntryName, Json)>, CorpusError> {
    let mut answers = Vec::new();

    for vector in file.vectors()? {
        let Some(text) = vector.input().get("text").and_then(Json::as_str) else {
            return Err(file.malformed(vector, "text is not a string"));
        };

        let Ok(stamp) = Stamp::parse(text) else {
            let members = BTreeMap::from([("valid".into(), Json::Bool(false))]);
            answers.push((vector.name().clone(), Json::Object(Object::new(members))));
            continue;
        };

        let encoded = stamp.to_string();
        if encoded != text {
            let members = BTreeMap::from([("reencoded".into(), Json::String(encoded.into()))]);
            answers.push((vector.name().clone(), Json::Object(Object::new(members))));
            continue;
        }

        let Ok(ms) = Number::new(stamp.ms() as f64) else {
            unreachable!("a stamp's ms is a safe integer");
        };
        let members = BTreeMap::from([
            ("valid".into(), Json::Bool(true)),
            ("ms".into(), Json::Number(ms)),
            (
                "counter".into(),
                Json::Number(Number::from(stamp.counter())),
            ),
            ("actor".into(), Json::String(stamp.actor().as_str().into())),
        ]);
        answers.push((vector.name().clone(), Json::Object(Object::new(members))));
    }

    Ok(answers)
}

pub fn order(file: &CorpusFile) -> Result<Vec<(EntryName, Json)>, CorpusError> {
    let mut answers = Vec::new();

    for vector in file.vectors()? {
        let input = vector.input();
        let a = input.get("a").and_then(Json::as_str).and_then(|text| Stamp::parse(text).ok());
        let Some(a) = a else {
            return Err(file.malformed(vector, "a is not a stamp"));
        };
        let b = input.get("b").and_then(Json::as_str).and_then(|text| Stamp::parse(text).ok());
        let Some(b) = b else {
            return Err(file.malformed(vector, "b is not a stamp"));
        };

        let order = match a.cmp(&b) {
            Ordering::Less => -1.0,
            Ordering::Equal => 0.0,
            Ordering::Greater => 1.0,
        };
        let Ok(order) = Number::new(order) else {
            unreachable!("an order is a finite number");
        };
        let members = BTreeMap::from([("order".into(), Json::Number(order))]);
        answers.push((vector.name().clone(), Json::Object(Object::new(members))));
    }

    Ok(answers)
}

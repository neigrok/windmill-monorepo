use std::collections::{BTreeMap, BTreeSet};

use sync_core::id::{DeriveRule, DerivedStem};
use sync_core::json::{Json, Object};
use sync_core::number::Number;

use crate::corpus::CorpusFile;
use crate::errors::CorpusError;
use crate::names::EntryName;

pub fn ids(file: &CorpusFile) -> Result<Vec<(EntryName, Json)>, CorpusError> {
    let mut answers = Vec::new();

    for vector in file.vectors()? {
        let input = vector.input();
        let Some(label) = input.get("label").and_then(Json::as_str) else {
            return Err(file.malformed(vector, "label is not a string"));
        };
        let Some(fallback) = input.get("fallback").and_then(Json::as_str) else {
            return Err(file.malformed(vector, "fallback is not a string"));
        };
        let taken: Option<BTreeSet<Box<str>>> = input
            .get("taken")
            .and_then(Json::as_array)
            .and_then(|taken| taken.iter().map(|id| id.as_str().map(Box::from)).collect());
        let Some(taken) = taken else {
            return Err(file.malformed(vector, "taken is not a list of strings"));
        };

        let max_chars = input
            .get("maxChars")
            .map(|bound| {
                let max_chars = bound.as_number().and_then(Number::safe_integer);
                max_chars
                    .and_then(|max_chars| usize::try_from(max_chars).ok())
                    .ok_or_else(|| file.malformed(vector, "maxChars is not a count"))
            })
            .transpose()?;

        let derived = DeriveRule::new(fallback, max_chars)
            .and_then(|rule| DerivedStem::new(&rule, label))
            .and_then(|stem| stem.first_free(&taken));
        let member = match derived {
            Ok(id) => ("id".into(), Json::String(id.into())),
            Err(_) => ("error".into(), Json::Bool(true)),
        };
        let members = BTreeMap::from([member]);
        answers.push((vector.name().clone(), Json::Object(Object::new(members))));
    }

    Ok(answers)
}

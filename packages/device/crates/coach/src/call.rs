use std::collections::BTreeSet;
use std::fmt;

use device_ai::words::{WordedJson, Words};

// One ability the model asks for. Its name and its input are the model's own words, so neither is printed.
#[derive(Clone, PartialEq)]
pub struct AbilityCall {
    id: Box<str>,
    name: Box<str>,
    input: WordedJson,
}

impl AbilityCall {
    // The calls of a model's message, or none where it holds no call, one that is not whole, or two under one id.
    pub fn parsed(message: &WordedJson) -> Option<Vec<AbilityCall>> {
        let parts = message.json().get("parts")?.as_array()?.iter();
        let called = parts.filter_map(|part| part.get("toolCall"));
        let calls = called.map(|call| {
            Some(AbilityCall {
                id: call.get("id")?.as_str()?.into(),
                name: call.get("name")?.as_str()?.into(),
                input: WordedJson::new(call.get("input")?.clone()),
            })
        });
        let calls = calls.collect::<Option<Vec<AbilityCall>>>()?;

        let ids: BTreeSet<&str> = calls.iter().map(AbilityCall::id).collect();
        let is_answerable = !calls.is_empty() && ids.len() == calls.len();
        is_answerable.then_some(calls)
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn input(&self) -> &WordedJson {
        &self.input
    }
}

impl fmt::Debug for AbilityCall {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "AbilityCall({:?})", self.input)
    }
}

// What an ability gave, for the model to read. A refusal is one of the profile's codes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AbilityResult {
    Done(Words),
    Refused(&'static str),
}

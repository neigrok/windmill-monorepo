use std::collections::BTreeMap;

use sync_core::clock::Hlc;
use sync_core::json::{Json, Object};
use sync_core::number::Number;
use sync_core::stamp::{Actor, Stamp};

use crate::corpus::{CorpusFile, Vector};
use crate::errors::CorpusError;
use crate::names::EntryName;

pub fn operations(file: &CorpusFile) -> Result<Vec<(EntryName, Json)>, CorpusError> {
    let mut answers = Vec::new();

    for vector in file.vectors()? {
        let input = vector.input();
        let actor =
            input.get("actor").and_then(Json::as_str).and_then(|actor| Actor::new(actor).ok());
        let Some(actor) = actor else {
            return Err(file.malformed(vector, "actor is not a stamp actor"));
        };
        let clock = input.get("clock");
        let ms = clock.and_then(|clock| clock.get("ms")).and_then(Operation::natural);
        let Some(ms) = ms else {
            return Err(file.malformed(vector, "clock.ms is not a natural number"));
        };
        let counter = clock
            .and_then(|clock| clock.get("counter"))
            .and_then(Operation::natural)
            .and_then(|counter| u32::try_from(counter).ok());
        let Some(counter) = counter else {
            return Err(file.malformed(vector, "clock.counter is not a natural number below 2^32"));
        };

        let Ok(mut clock) = Hlc::new(ms, counter, actor) else {
            return Err(file.malformed(vector, "the clock is beyond 2^53 ms"));
        };

        let Some(operations) = Operation::all(vector) else {
            return Err(file.malformed(vector, "an operation is neither a tick nor an observation"));
        };
        let mut stamps = Vec::new();
        for operation in operations {
            match operation {
                Operation::Tick(phys_now) => {
                    let Ok(stamp) = clock.tick(phys_now) else {
                        return Err(file.malformed(vector, "a tick passes 2^53 ms"));
                    };
                    stamps.push(Json::String(stamp.to_string().into()));
                }
                Operation::Observe(stamp) => clock.observe(&stamp),
            }
        }

        let Ok(ms) = Number::new(clock.ms() as f64) else {
            unreachable!("a clock's ms is a safe integer");
        };
        let pair = BTreeMap::from([
            ("ms".into(), Json::Number(ms)),
            (
                "counter".into(),
                Json::Number(Number::from(clock.counter())),
            ),
        ]);
        let members = BTreeMap::from([
            ("stamps".into(), Json::Array(stamps.into())),
            ("clock".into(), Json::Object(Object::new(pair))),
        ]);
        answers.push((vector.name().clone(), Json::Object(Object::new(members))));
    }

    Ok(answers)
}

pub enum Operation {
    Tick(u64),
    Observe(Stamp),
}

impl Operation {
    pub fn all(vector: &Vector) -> Option<Vec<Self>> {
        let input = vector.input();

        if let Some(phys_now) = input.get("physNow") {
            return phys_now
                .as_array()?
                .iter()
                .map(|ms| Self::natural(ms).map(Self::Tick))
                .collect();
        }

        let operations = input.get("ops")?.as_array()?;
        operations.iter().map(Self::new).collect()
    }

    pub fn new(operation: &Json) -> Option<Self> {
        match (operation.get("tick"), operation.get("observe")) {
            (Some(phys_now), None) => Self::natural(phys_now).map(Self::Tick),
            (None, Some(stamp)) => {
                stamp.as_str().and_then(|stamp| Stamp::parse(stamp).ok()).map(Self::Observe)
            }
            (Some(_), Some(_)) | (None, None) => None,
        }
    }

    pub fn natural(value: &Json) -> Option<u64> {
        let integer = value.as_number().and_then(Number::safe_integer)?;
        u64::try_from(integer).ok()
    }
}

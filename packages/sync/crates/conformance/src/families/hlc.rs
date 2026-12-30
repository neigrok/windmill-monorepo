use std::collections::BTreeMap;

use sync_core::clock::Hlc;
use sync_core::json::{Json, Object, ObjectBuilder};
use sync_core::number::Number;
use sync_core::stamp::{Actor, Stamp};
use sync_replica::clock::{ClockReading, OffsetSample, ServerOffset};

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
                    stamps.push(stamp.to_json());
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

// `hlc/offset.json`: the samples, the offset and the reading a replica keeps after a run of responses.
pub fn offsets(file: &CorpusFile) -> Result<Vec<(EntryName, Json)>, CorpusError> {
    let mut answers = Vec::new();

    for vector in file.vectors()? {
        let Some(responses) = vector.input().get("responses").and_then(Json::as_array) else {
            return Err(file.malformed(vector, "responses is not a list"));
        };

        let mut offset = ServerOffset::new(Vec::new(), 0, None);
        for response in responses {
            let server_time = response.get("serverTime").and_then(Operation::natural);
            let send = response.get("send").and_then(ClockReading::parse);
            let recv = response.get("recv").and_then(ClockReading::parse);
            let (Some(server_time), Some(send), Some(recv)) = (server_time, send, recv) else {
                return Err(file.malformed(
                    vector,
                    "a response is not a server time between two readings",
                ));
            };

            offset = offset.sampled(server_time, &send, &recv);
        }

        let samples = offset.samples().iter().map(OffsetSample::to_json).collect();
        let reading = offset.clock_reading().map_or(Json::Null, ClockReading::to_json);
        let answer = ObjectBuilder::new()
            .json("samples", Json::Array(samples))
            .json(
                "serverOffsetMs",
                Json::Number(Number::integer(offset.server_offset_ms())),
            )
            .json("clockReading", reading);
        answers.push((vector.name().clone(), answer.object()));
    }

    Ok(answers)
}

// `hlc/jump.json`: whether two readings of the device's clocks straddle a jump.
pub fn jumps(file: &CorpusFile) -> Result<Vec<(EntryName, Json)>, CorpusError> {
    let mut answers = Vec::new();

    for vector in file.vectors()? {
        let before = vector.input().get("before").and_then(ClockReading::parse);
        let after = vector.input().get("after").and_then(ClockReading::parse);
        let (Some(before), Some(after)) = (before, after) else {
            return Err(file.malformed(vector, "before and after are not two clock readings"));
        };

        let answer = ObjectBuilder::new().bool("jumped", before.jumped(&after));
        answers.push((vector.name().clone(), answer.object()));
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
        value.as_number().and_then(Number::safe_count)
    }
}

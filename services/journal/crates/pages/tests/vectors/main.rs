#![cfg(test)]

mod admission;
mod decode;
mod encode;

use std::fs;
use std::path::Path;

use pages::clock::{ContentClock, DocumentStamp, EpochMillis};
use serde_json::{Value, json};

use crate::admission::Admission;
use crate::decode::{Command, Stopped};

#[test]
fn a_page_is_saved_and_claimed_as_the_corpus_expects_and_the_rest_is_the_binding_s() {
    let cases = corpus("journal/sync/corpus/admit.json");

    let mut left_to_the_binding = Vec::new();
    for case in &cases {
        let name = case["name"].as_str().unwrap();
        let admission = Admission::new(&case["input"]);
        if admission == Err(Stopped::BeforeTheRules) {
            left_to_the_binding.push(name);
            continue;
        }

        assert_eq!(admission, Admission::expected(case), "{name}");
    }

    assert_eq!(cases.len(), 134);
    assert_eq!(
        left_to_the_binding,
        [
            "pending cannot resurrect retired state",
            "replica bare delta forbidden",
            "server bare delta forbidden",
            "internal marker cannot be smuggled",
            "bare delta beside command forbidden",
            "fractional mood",
            "strict source",
            "missing body invalid",
            "claim receipt replay no writes",
            "changed claim receipt conflicts",
            "claim prototype id constructor replay",
            "claim prototype id constructor changed conflicts",
            "claim prototype id toString replay",
            "claim prototype id toString changed conflicts",
            "claim prototype id hasOwnProperty replay",
            "claim prototype id hasOwnProperty changed conflicts",
            "claim prototype id __proto__ replay",
            "claim prototype id __proto__ changed conflicts",
            "a claim answered before its day was cleared, and asked again after it, writes nothing",
            "a save that says nothing of its page is invalid",
        ]
    );
}

#[test]
fn a_page_s_values_and_its_clock_answer_as_every_device_s_do() {
    let cases = corpus("journal/domain/values.json");

    let mut answered_count = 0;
    let mut left_to_the_engine = Vec::new();
    for case in &cases {
        let name = case["name"].as_str().unwrap();
        let input = &case["input"];
        let answer = match input["op"].as_str() {
            Some("command") => Command::new(&input["args"]).map(|command| encode::args(&command)),
            Some("ContentClock.valid") => decode::stamp(&input["stamp"]).map(|_| json!(true)),
            Some("ContentClock.advance") => advance(input),
            Some(
                "PendingClaim.reconcileBody"
                | "PendingClaim.edit"
                | "EditorDraft.adopt"
                | "EditorDraft.typedOver"
                | "JournalWriting.editorTakesPage"
                | "deviceRow",
            )
            | None => continue,
            Some(op) => panic!("{op} is neither a page's rule nor named a device's"),
        };
        if answer == Err(Stopped::BeforeTheRules) {
            left_to_the_engine.push(name);
            continue;
        }

        answered_count += 1;
        let expect = &case["expect"];
        let is_valid = expect.get("valid").filter(|valid| **valid == json!(true));
        let expected = expect.get("args").or(expect.get("stamp")).or(is_valid);
        assert_eq!(answer.ok().as_ref(), expected, "{name}");
    }

    assert_eq!(cases.len(), 180);
    assert_eq!(answered_count, 67);
    assert_eq!(
        left_to_the_engine,
        [
            "SavePage rejects a fractional scale",
            "SavePage rejects a string scale",
            "SavePage rejects unknown source",
            "SavePage rejects body U+0000",
            "SavePage requires the mood member even when null",
            "ClaimPage rejects a fractional scale",
            "ClaimPage rejects a string scale",
            "ClaimPage rejects unknown source",
            "ClaimPage rejects body U+0000",
            "ClaimPage requires the mood member even when null",
            "ClaimPage rejects U+0000 in the receipt id",
            "SavePage rejects a fractional millisecond",
            "SavePage rejects actor U+0000 through its bound spec",
            "ContentClock validates fractional counter",
            "ContentClock validates missing actor",
            "ContentClock validates null stamp",
        ]
    );
}

fn corpus(file: &str) -> Vec<Value> {
    let contract = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../packages/api-contract");
    serde_json::from_str(&fs::read_to_string(contract.join(file)).unwrap()).unwrap()
}

// A device ticks its own clock by the same rule and signs with its own actor, so the pair is compared under it.
fn advance(input: &Value) -> Result<Value, Stopped> {
    let clock = ContentClock::new(decode::pair(&input["clock"])?);
    let now = EpochMillis::new(input["now"].as_u64().unwrap());
    let observed = match input["observed"].is_null() {
        true => DocumentStamp::UNSET,
        false => decode::stamp(&input["observed"])?,
    };

    let ticked = clock.tick(&observed, now).map_err(|_| Stopped::Invalid)?;
    let stamp = DocumentStamp::new(ticked.pair(), input["actor"].as_str().unwrap())?;
    Ok(encode::stamp(&stamp))
}

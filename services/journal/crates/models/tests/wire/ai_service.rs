use std::collections::HashSet;

use echoes::answers::Refusal;
use echoes::ids::PassageId;
use echoes::passages::Atoms;
use echoes::ports::{CallId, Curator, Pass, Segmenter};
use echoes::retrieval::{EmbeddedPassage, Embedding};
use echoes::rules::SelectionRules;
use echoes::selection::PageSelection;
use echoes::verdicts::{CuratorQuestion, Verdict};
use models::ai_service::AiServiceClient;
use product_journal::day::Day;
use serde_json::json;

use crate::played::{Asked, Played};

// The question about a page of one passage that shares a word with one of a year before.
pub fn question() -> CuratorQuestion {
    let passage = |id: i64, day: &str, text: &str, components: &[f32]| {
        let embedding = Embedding::new(components.to_vec()).unwrap();
        EmbeddedPassage::new(
            PassageId::new(id),
            Day::new(day).unwrap(),
            text.to_owned(),
            embedding,
        )
    };
    let page = [passage(1, "2026-10-01", "marta saw a quokka", &[1.0, 0.0])];
    let older = [passage(2, "2025-10-01", "marta fed a quokka", &[0.6, 0.8])];

    let rules = SelectionRules::SHIPPED;
    let selection = PageSelection::new(&page, &older, &HashSet::new(), &rules, 0);
    CuratorQuestion::new(&page, &older, selection.pairings()).unwrap()
}

#[tokio::test]
async fn each_question_goes_to_the_text_door_under_its_pass_with_its_prompt_and_its_form() {
    let answers = vec![
        Played::completed(&json!({"starts": [1, 3, "x"]})),
        Played::completed(&json!({"verdicts": [
            {"pairing": 1, "related": true, "relation": 0.75, "speaker_is_self": false},
            {"pairing": 2, "related": true, "relation": "strong", "speaker_is_self": false},
        ]})),
    ];
    let (service, address) = Played::serve(answers).await;
    let client = AiServiceClient::new(address.join("ai/").unwrap()).unwrap();
    let pass = Pass::new("signed").unwrap();
    let call = CallId::new([7; 16]);

    let starts = client.find_starts(&pass, &call, "1. Big task\n2. Small task\n").await;
    let verdicts = client.judge(&pass, &call, &question()).await;

    assert_eq!(starts, Ok(vec![1, 3]));
    assert_eq!(verdicts, Ok(vec![Verdict::new(1, true, 0.75, false)]));

    let asked = |prompt: &str, text: &str, schema| Asked {
        line: "PUT /ai/v1/calls/07070707070707070707070707070707/text?label=echoes".to_owned(),
        authorization: Some("Bearer signed".to_owned()),
        body: json!({
            "model": "medium",
            "effort": "low",
            "cache": false,
            "system": [prompt],
            "messages": [{"role": "user", "parts": [{"text": text}]}],
            "output": {"maxTokens": 16_000, "schema": schema},
        }),
    };
    let list = |name: &str, items| {
        json!({
            "type": "object",
            "properties": {name: {"type": "array", "items": items}},
            "required": [name],
            "additionalProperties": false,
        })
    };
    let verdict = json!({
        "type": "object",
        "properties": {
            "pairing": {"type": "integer"},
            "related": {"type": "boolean"},
            "relation": {"type": "number"},
            "speaker_is_self": {"type": "boolean"},
        },
        "required": ["pairing", "related", "relation", "speaker_is_self"],
        "additionalProperties": false,
    });
    assert_eq!(
        service.asked(),
        [
            asked(
                Atoms::PROMPT,
                "1. Big task\n2. Small task\n",
                list("starts", json!({"type": "integer"}))
            ),
            asked(
                CuratorQuestion::PROMPT,
                question().text(),
                list("verdicts", verdict)
            ),
        ]
    );
}

#[tokio::test]
async fn a_call_that_breaks_off_is_asked_again_by_its_name_once() {
    let call = "PUT /v1/calls/00000000000000000000000000000001/text?label=echoes";
    let mut call_id = [0; 16];
    call_id[15] = 1;
    let refusal = |code: &str| (429, json!({ "code": code }).to_string());

    let mut told = Vec::new();
    for answers in [
        vec![
            Played::broken_off(),
            Played::completed(&json!({"starts": [1]})),
        ],
        vec![Played::broken_off()],
        // The door in front of the service answers for it, with a page of its own.
        vec![(502, "bad gateway".to_owned())],
        // Said before the call is looked up, so the first ask may have been paid for all the same.
        vec![Played::broken_off(), refusal("rate_limited")],
        vec![Played::broken_off(), refusal("subject_exhausted")],
        vec![refusal("subject_exhausted")],
        vec![Played::completed(&json!({"verdicts": []}))],
    ] {
        let (service, address) = Played::serve(answers).await;
        let client = AiServiceClient::new(address).unwrap();
        let pass = Pass::new("signed").unwrap();
        let starts = client.find_starts(&pass, &CallId::new(call_id), "1. Big task\n").await;
        assert!(service.lines().iter().all(|line| line == call));
        told.push((starts, service.lines().len()));
    }
    // The first may have been paid for, the second never was.
    let mut away = Vec::new();
    for address in [Played::gone_after_one().await, Played::nowhere().await] {
        let client = AiServiceClient::new(address).unwrap();
        let pass = Pass::new("signed").unwrap();
        away.push(client.find_starts(&pass, &CallId::new(call_id), "1. Big task\n").await);
    }

    assert_eq!(
        told,
        [
            (Ok(vec![1]), 2),
            (Err(Refusal::NoAnswer), 2),
            (Err(Refusal::NoAnswer), 2),
            (Err(Refusal::NoAnswer), 2),
            (Err(Refusal::SubjectExhausted), 2),
            (Err(Refusal::SubjectExhausted), 1),
            (Err(Refusal::Unusable), 1),
        ]
    );
    assert_eq!(
        away,
        [Err(Refusal::NoAnswer), Err(Refusal::ServiceUnavailable)]
    );
}

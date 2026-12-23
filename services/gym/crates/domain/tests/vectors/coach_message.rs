use std::fs;
use std::path::Path;

use domain::coach::{CallOutcome, Created, CreatedKind, Round, Tally, WeekInstant};
use serde_json::{Value, json};

#[test]
fn a_message_s_calls_and_receipt_hold_what_the_shared_schema_admits() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../../packages/api-contract/gym/domain/coach-message.schema.json");
    let schema: Value = serde_json::from_str(&fs::read_to_string(file).unwrap()).unwrap();
    let definitions = &schema["$defs"];

    let outcomes = CallOutcome::all().map(CallOutcome::name);
    let created_kinds = CreatedKind::all().map(CreatedKind::name);
    assert_eq!(definitions["outcome"]["enum"], json!(outcomes));
    assert_eq!(
        definitions["records"]["items"]["properties"]["t"]["enum"],
        json!(created_kinds)
    );

    let created_id = &definitions["records"]["items"]["properties"]["id"]["pattern"];
    let created_length = Created::ID_LENGTH;
    let round_length = Round::LENGTH;
    assert_eq!(*round_length.start(), *round_length.end());
    assert_eq!(
        json!([
            created_id,
            definitions["logId"]["pattern"],
            definitions["round"]["pattern"]
        ]),
        json!([
            format!(
                "^[A-Za-z0-9_-]{{{},{}}}$",
                created_length.start(),
                created_length.end()
            ),
            "^[A-Za-z0-9_-]{8,64}$",
            format!("^[A-Za-z0-9_-]{{{}}}$", round_length.start()),
        ])
    );

    let week = &definitions["served"]["properties"]["weeks"]["items"];
    assert_eq!(
        definitions["count"],
        json!({ "type": "integer", "minimum": 0, "maximum": Tally::MAX_COUNT })
    );
    assert_eq!(
        *week,
        json!({
            "type": "integer",
            "minimum": WeekInstant::RANGE.start(),
            "maximum": WeekInstant::RANGE.end(),
        })
    );

    let required = |shape: &Value| shape["required"].clone();
    let receipt = &schema["properties"]["receipt"];
    assert_eq!(
        json!([
            required(&definitions["servedCall"]),
            required(&definitions["countedCall"]),
            required(&definitions["served"]),
            required(&definitions["tally"]),
            required(receipt),
        ]),
        json!([
            ["callId", "name", "outcome", "created", "read"],
            [
                "callId",
                "name",
                "outcome",
                "created",
                "read",
                "readTruncated"
            ],
            ["sessions", "sets", "weeks"],
            ["sets", "sessions", "weeks"],
            ["read", "results"],
        ])
    );
}

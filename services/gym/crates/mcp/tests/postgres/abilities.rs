use std::path::Path;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::support::{AgentGym, with_postgres};

// One ability called over an account's records, as every device's Coach is held to answer it.
#[derive(Deserialize)]
struct AbilityCase {
    case: String,
    now: u64,
    given: Given,
    call: AbilityCall,
    expect: Expected,
}

#[derive(Deserialize)]
struct Given {
    records: Vec<Value>,
    #[serde(default)]
    shares: Vec<String>,
}

#[derive(Deserialize)]
struct AbilityCall {
    name: String,
    input: Value,
}

#[derive(Deserialize)]
struct Expected {
    result: Option<Value>,
    refused: Option<String>,
}

impl AbilityCase {
    // A repeat is known by the receipt of the call it repeats, which no record tells of: the harness sends that call first.
    fn is_repeat(&self) -> bool {
        // An edit or a deletion names a note that stands, and makes none.
        if ["edit_note", "delete_note"].contains(&self.call.name.as_str()) {
            return false;
        }

        let sent = self.call.input.get("id");
        let stands = self.given.records.iter().any(|record| record.get("id") == sent);
        stands && self.expect.result.is_some()
    }

    // What stands before the call is first sent: not the record it makes.
    fn records(&self) -> Vec<Value> {
        let made = self.call.input.get("id").filter(|_| self.is_repeat());
        let standing = self.given.records.iter();
        standing.filter(|record| made.is_none() || record.get("id") != made).cloned().collect()
    }

    // What this server says of itself where a device would name its own Coach, and a token no test can foresee.
    fn compared(answer: Value) -> Value {
        let mut answer = answer;
        if let Some(source) = answer.pointer_mut("/proposal/source") {
            *source = json!({"door": "ask"});
        }
        if let Some(token) = answer.get("token").and_then(Value::as_str).map(str::to_owned) {
            let url = answer["url"].as_str().unwrap().replace(&token, "s1");
            answer["url"] = json!(url);
            answer["token"] = json!("s1");
        }
        answer
    }
}

#[tokio::test]
async fn every_ability_a_tool_serves_answers_as_the_contract_says() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../../packages/api-contract/gym/abilities-3");
    let mut files: Vec<_> =
        std::fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path()).collect();
    files.sort();

    let mut answered = 0;
    let mut differing = Vec::new();
    with_postgres("abilities", async |stores, options| {
        for file in &files {
            let cases: Vec<AbilityCase> =
                serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
            for case in cases {
                let records = case.records();
                let gym =
                    AgentGym::new(stores, options, case.now, &records, &case.given.shares).await;
                let name = format!("gym_{}", case.call.name);
                // The one ability no agent has: a workout in progress is the device's.
                if !gym.names().contains(name.as_str()) {
                    assert_eq!(case.call.name, "propose_workout_change");
                    continue;
                }

                if case.is_repeat() {
                    gym.call(&name, case.call.input.clone()).await.unwrap();
                }
                let expected = match (case.expect.result, case.expect.refused) {
                    (Some(result), None) => Ok(result),
                    (None, Some(code)) => Err(code),
                    (Some(_), Some(_)) | (None, None) => panic!("{} expects nothing", case.case),
                };
                let answer = match gym.call(&name, case.call.input).await {
                    Ok(answer) => Ok(AbilityCase::compared(answer)),
                    Err(refusal) => Err(refusal.outcome().to_owned()),
                };
                answered += 1;
                if answer != expected {
                    differing.push(format!(
                        "{name}, {}:\n  {answer:?}\n  {expected:?}",
                        case.case
                    ));
                }
            }
        }
    })
    .await;

    assert_eq!(differing.join("\n"), "");
    assert_eq!(answered, 151);
}

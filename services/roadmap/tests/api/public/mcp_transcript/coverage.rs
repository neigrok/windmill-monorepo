use std::collections::BTreeSet;
use std::fs;

use serde_json::{Value, json};

use crate::public::mcp_transcript::records::{Step, Transcript};

// What calls may say, by path: a tool, each argument (`roadmap_get_tree.fields[]`), and each value a schema lists.
struct CallPaths {
    paths: BTreeSet<String>,
}

impl CallPaths {
    fn declared(catalogue: &Value) -> CallPaths {
        let mut paths = BTreeSet::new();
        let tools = catalogue["tools"].as_array().unwrap().iter();
        let mut unread: Vec<(String, &Value)> = tools
            .map(|tool| {
                (
                    tool["name"].as_str().unwrap().to_owned(),
                    &tool["inputSchema"],
                )
            })
            .collect();

        while let Some((path, schema)) = unread.pop() {
            let listed = match schema["type"].as_str() {
                Some("boolean") => vec![json!(false), json!(true)],
                Some(_) | None => schema["enum"].as_array().cloned().unwrap_or_default(),
            };
            paths.extend(listed.iter().map(|value| format!("{path} = {value}")));

            for (name, property) in schema["properties"].as_object().into_iter().flatten() {
                unread.push((format!("{path}.{name}"), property));
            }
            if let Some(items) = schema.get("items") {
                unread.push((format!("{path}[]"), items));
            }
            paths.insert(path);
        }

        CallPaths { paths }
    }

    // What the steps answered without an error sent; a null is as an argument left out.
    fn answered(steps: &[Step]) -> CallPaths {
        let mut paths = BTreeSet::new();
        let mut unread: Vec<(String, &Value)> = Vec::new();
        for step in steps.iter().filter(|step| step.method() == "tools/call") {
            let answer: Value = serde_json::from_str(step.answer()).unwrap();
            if answer["isError"] == json!(false) {
                let tool = step.params()["name"].as_str().unwrap();
                unread.push((tool.to_owned(), &step.params()["arguments"]));
            }
        }

        while let Some((path, sent)) = unread.pop() {
            match sent {
                Value::Null => continue,
                Value::Bool(_) | Value::Number(_) | Value::String(_) => {
                    paths.insert(format!("{path} = {sent}"));
                }
                Value::Array(items) => {
                    unread.extend(items.iter().map(|item| (format!("{path}[]"), item)));
                }
                Value::Object(fields) => {
                    unread.extend(
                        fields.iter().map(|(name, field)| (format!("{path}.{name}"), field)),
                    );
                }
            }
            paths.insert(path);
        }

        CallPaths { paths }
    }
}

#[test]
fn the_session_has_an_answer_to_every_tool_argument_and_listed_value_its_catalogue_declares() {
    let transcript = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../../packages/api-contract/roadmap/mcp/transcript.jsonl"
    ));
    let transcript = Transcript::new(&transcript.unwrap());
    let catalogue: Value = serde_json::from_str(transcript.steps()[0].answer()).unwrap();

    let declared = CallPaths::declared(&catalogue);
    let answered = CallPaths::answered(transcript.steps());
    let unsent: Vec<&String> = declared.paths.difference(&answered.paths).collect();

    assert!(
        unsent.is_empty(),
        "no step that succeeds sends {} of what the catalogue declares:\n{unsent:#?}",
        unsent.len()
    );
}

use std::collections::BTreeSet;
use std::fs;

use serde_json::{Value, json};

use crate::internal::mcp_transcript::records::{ServiceAnswers, Step, Transcript};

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
                Some(_) => schema["enum"].as_array().cloned().unwrap_or_default(),
                None => panic!("{path} declares no one type, so what it may hold goes unread"),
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
fn the_session_has_an_answer_to_all_the_services_catalogue_declares_but_the_folders_the_old_door_has_not()
 {
    let contract = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../../packages/api-contract/roadmap/mcp"
    );
    let transcript = fs::read_to_string(format!("{contract}/transcript.jsonl")).unwrap();
    let transcript = Transcript::new(&transcript);
    let lines = fs::read_to_string(format!("{contract}/service-answers.jsonl")).unwrap();
    let lines = ServiceAnswers::new(&lines);
    let catalogue: Value = serde_json::from_str(lines.line(0).unwrap().answer()).unwrap();

    let declared = CallPaths::declared(&catalogue);
    let answered = CallPaths::answered(transcript.steps());
    let unsent: Vec<&String> = declared.paths.difference(&answered.paths).collect();

    assert_eq!(
        unsent,
        [
            "roadmap_create_tree.folder",
            "roadmap_list_trees.folder",
            "roadmap_update_folders",
            "roadmap_update_folders.requestId",
            "roadmap_update_folders.rows",
            "roadmap_update_folders.rows[]",
            "roadmap_update_folders.rows[].folderId",
            "roadmap_update_folders.rows[].guide",
            "roadmap_update_folders.rows[].name",
            "roadmap_update_folders.rows[].op",
            "roadmap_update_folders.rows[].op = \"change\"",
            "roadmap_update_folders.rows[].op = \"create\"",
            "roadmap_update_folders.rows[].op = \"delete\"",
            "roadmap_update_folders.rows[].op = \"file\"",
            "roadmap_update_folders.rows[].op = \"ungroup\"",
            "roadmap_update_folders.rows[].roadmaps",
            "roadmap_update_folders.rows[].roadmaps[]",
            "roadmap_update_folders.rows[].treeId",
            "roadmap_update_tree.folder",
        ],
        "what the catalogue declares and no step that succeeds sends"
    );
}

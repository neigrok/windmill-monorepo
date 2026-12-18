use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::Arc;

use binding::codec::RecordCodec;
use binding::stored_account::{AccountRead, StoredAccount};
use binding::stored_marks::StoredMarks;
use binding::stored_tree::StoredTree;
use domain::plans::planned::Caller;
use domain::reads::head::Around;
use domain::reads::reading::TreeRead;
use mcp::arguments::Arguments;
use mcp::shapes::AppOrigin;
use mcp::tools::get_tree::GetTree;
use serde_json::Value;
use sync_server::ports::store::ReadTransaction;

use crate::errors::CopyError;

// The C++ server's `get_tree` answers, each read by its roadmap's owner with every field, beside the arguments each
// was asked with: `get_tree.json` and `get_tree_arguments.json` of one directory, both keyed by tree id.
pub struct CppAnswers {
    answers: BTreeMap<String, CppAnswer>,
}

impl CppAnswers {
    pub fn read(directory: &Path) -> Result<CppAnswers, CopyError> {
        let unread = |cause: String| CopyError::UnreadAnswers { cause };
        let read_keyed = |name: &str| -> Result<BTreeMap<String, Value>, CopyError> {
            let text = fs::read(directory.join(name))
                .map_err(|error| unread(format!("{name}: {error}")))?;
            let Ok(Value::Object(keyed)) = serde_json::from_slice::<Value>(&text) else {
                return Err(unread(format!("{name} is no JSON object keyed by tree id")));
            };
            Ok(keyed.into_iter().collect())
        };

        let expected = read_keyed("get_tree.json")?;
        let mut arguments = read_keyed("get_tree_arguments.json")?;
        if let Some(unanswered) = arguments.keys().find(|tree| !expected.contains_key(*tree)) {
            return Err(unread(format!(
                "get_tree.json holds no answer for {unanswered}"
            )));
        }

        let mut answers = BTreeMap::new();
        for (tree, expected) in expected {
            let Some(asked) = arguments.remove(&tree) else {
                return Err(unread(format!(
                    "get_tree_arguments.json holds no arguments for {tree}"
                )));
            };
            answers.insert(tree, CppAnswer::new(asked, expected));
        }

        Ok(CppAnswers { answers })
    }

    pub fn answers(&self) -> &BTreeMap<String, CppAnswer> {
        &self.answers
    }
}

// One roadmap's C++ answer and the arguments it was asked with.
pub struct CppAnswer {
    arguments: Value,
    expected: Value,
}

impl CppAnswer {
    pub fn new(arguments: Value, expected: Value) -> CppAnswer {
        CppAnswer {
            arguments,
            expected,
        }
    }

    pub fn arguments(&self) -> &Value {
        &self.arguments
    }

    // The C++ answer as the service is designed to answer it. The changes roadmap-service.md §7.4 names (output
    // schemas, the burned `active` status, protocol fixes) touch no payload of a row the C++ registry admits.
    pub fn expected(&self) -> &Value {
        &self.expected
    }
}

// The service's own `get_tree` of one roadmap, read as its owner reads it over MCP: the same arguments, the same
// keyed reads `ReadTree` makes, and the answer the tool shapes.
pub struct ServiceAnswer {
    answer: Value,
}

impl ServiceAnswer {
    pub async fn read<R: ReadTransaction>(
        codec: &Arc<RecordCodec>,
        read: &mut R,
        caller: &Caller,
        arguments: &Value,
        origin: &AppOrigin,
    ) -> Result<ServiceAnswer, String> {
        let arguments = Arguments::new(arguments).map_err(|refusal| refusal.to_string())?;
        let call = GetTree::new(&arguments).map_err(|refusal| refusal.to_string())?;
        let tree = call.tree();

        let found = StoredTree::find(codec, read, tree).await.map_err(|error| error.to_string())?;
        let Some(stored) = found else {
            return Err(format!("no such tree {}", tree.text()));
        };
        let head = stored.head();
        let account = match head.around(caller, call.around()) {
            Around::Tree => stored.around(codec, read).await.map_err(|error| error.to_string())?,
            Around::Account => {
                let taken = AccountRead::RoadmapsAndFolders;
                let whole = StoredAccount::find(codec, read, stored.owner(), taken).await;
                whole.map_err(|error| error.to_string())?.into_account()
            }
        };
        let Some(tree_read) = TreeRead::new(account, caller, tree, head.seq()) else {
            return Err(format!("{} is not readable by its owner", tree.text()));
        };
        let own_marks = StoredMarks::find(codec, read, caller.account(), tree).await;
        let own_marks = own_marks.map_err(|error| error.to_string())?;
        let tree_read = tree_read.with_own_marks(own_marks.into_marks());

        let answer = call.answer(&tree_read, origin).map_err(|refusal| refusal.to_string())?;
        Ok(ServiceAnswer { answer })
    }

    pub fn answer(&self) -> &Value {
        &self.answer
    }

    // Every place the answer departs from the one expected, as a JSON pointer: a value that differs, a member or
    // an item one side lacks. The values themselves are not named, since they are roadmap text.
    pub fn find_differences(&self, expected: &Value) -> Vec<String> {
        let mut differences = Vec::new();
        let mut unvisited = vec![(String::new(), expected, &self.answer)];
        while let Some((path, expected, answered)) = unvisited.pop() {
            match (expected, answered) {
                (Value::Object(expected), Value::Object(answered)) => {
                    let mut names: Vec<&String> = expected.keys().chain(answered.keys()).collect();
                    names.sort();
                    names.dedup();
                    for name in names.into_iter().rev() {
                        let member =
                            format!("{path}/{}", name.replace('~', "~0").replace('/', "~1"));
                        match (expected.get(name), answered.get(name)) {
                            (Some(expected), Some(answered)) => {
                                unvisited.push((member, expected, answered));
                            }
                            (Some(_), None) | (None, Some(_)) | (None, None) => {
                                differences.push(member);
                            }
                        }
                    }
                }
                (Value::Array(expected), Value::Array(answered)) => {
                    let length = expected.len().max(answered.len());
                    for index in (0..length).rev() {
                        let item = format!("{path}/{index}");
                        match (expected.get(index), answered.get(index)) {
                            (Some(expected), Some(answered)) => {
                                unvisited.push((item, expected, answered));
                            }
                            (Some(_), None) | (None, Some(_)) | (None, None) => {
                                differences.push(item);
                            }
                        }
                    }
                }
                (expected, answered) => {
                    if expected != answered {
                        differences.push(path);
                    }
                }
            }
        }

        differences.sort();
        differences
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn differences_are_named_by_their_json_pointer_alone() {
        let expected = json!({"seq": 23, "tree": {"title": "Learn to sail", "nodes": [{"id": "knots", "status": "none"}],
            "kinds": [{"id": "skill"}]}});
        let answered = ServiceAnswer {
            answer: json!({"seq": 23, "tree": {"title": "Learn to sail", "nodes": [{"id": "knots", "status": "complete"}],
                "kinds": [{"id": "skill"}, {"id": "theory"}], "guides": []}}),
        };

        let differences = answered.find_differences(&expected);

        assert_eq!(
            differences,
            ["/tree/guides", "/tree/kinds/1", "/tree/nodes/0/status"]
        );
    }
}

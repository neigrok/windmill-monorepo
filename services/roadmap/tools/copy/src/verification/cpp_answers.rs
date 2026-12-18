use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde_json::Value;

use crate::errors::CopyError;

// The C++ server's read answers the service's own reads are held to, as the fixture's generator writes them.
pub struct CppAnswers {
    get_tree: BTreeMap<String, CppPages>,
    list_trees: BTreeMap<String, CppPages>,
    activity: BTreeMap<String, Value>,
    gallery: BTreeMap<String, Vec<Value>>,
}

impl CppAnswers {
    // The asker of the gallery a viewer signed in as nobody sees.
    pub const ANONYMOUS: &'static str = "anonymous";

    pub fn new(
        get_tree: BTreeMap<String, CppPages>,
        list_trees: BTreeMap<String, CppPages>,
        activity: BTreeMap<String, Value>,
        gallery: BTreeMap<String, Vec<Value>>,
    ) -> CppAnswers {
        CppAnswers {
            get_tree,
            list_trees,
            activity,
            gallery,
        }
    }

    pub fn read(directory: &Path) -> Result<CppAnswers, CopyError> {
        let unread = |cause: String| CopyError::UnreadAnswers { cause };
        let read_keyed = |name: &str| -> Result<BTreeMap<String, Value>, CopyError> {
            let text = fs::read(directory.join(name))
                .map_err(|error| unread(format!("{name}: {error}")))?;
            let Ok(Value::Object(keyed)) = serde_json::from_slice::<Value>(&text) else {
                return Err(unread(format!("{name} is no JSON object keyed by id")));
            };
            Ok(keyed.into_iter().collect())
        };
        let read_pages = |name: &str| -> Result<BTreeMap<String, Vec<Value>>, CopyError> {
            let mut keyed = BTreeMap::new();
            for (key, pages) in read_keyed(name)? {
                let Value::Array(pages) = pages else {
                    return Err(unread(format!("{name} holds no list of pages for {key}")));
                };
                keyed.insert(key, pages);
            }
            Ok(keyed)
        };
        let paired =
            |answers: &str, arguments: &str| -> Result<BTreeMap<String, CppPages>, CopyError> {
                let pages = read_pages(answers)?;
                let mut asked = read_keyed(arguments)?;
                if let Some(unanswered) = asked.keys().find(|key| !pages.contains_key(*key)) {
                    return Err(unread(format!(
                        "{answers} holds no answer for {unanswered}"
                    )));
                }

                let mut paired = BTreeMap::new();
                for (key, pages) in pages {
                    let Some(arguments) = asked.remove(&key) else {
                        return Err(unread(format!("{arguments} holds no arguments for {key}")));
                    };
                    paired.insert(key, CppPages::new(arguments, pages));
                }
                Ok(paired)
            };

        Ok(CppAnswers::new(
            paired("get_tree.json", "get_tree_arguments.json")?,
            paired("list_trees.json", "list_trees_arguments.json")?,
            read_keyed("activity.json")?,
            read_pages("gallery.json")?,
        ))
    }

    // Each alive tree's `get_tree` pages, by tree id.
    pub fn get_tree(&self) -> &BTreeMap<String, CppPages> {
        &self.get_tree
    }

    // Each owner's `list_trees` pages, by account id.
    pub fn list_trees(&self) -> &BTreeMap<String, CppPages> {
        &self.list_trees
    }

    // Each alive tree's whole activity, by tree id.
    pub fn activity(&self) -> &BTreeMap<String, Value> {
        &self.activity
    }

    // The gallery's pages, by the account that asked or `ANONYMOUS`.
    pub fn gallery(&self) -> &BTreeMap<String, Vec<Value>> {
        &self.gallery
    }

    // Every place an answer departs from the one expected, by JSON pointer alone, never by value.
    pub fn find_differences(expected: &Value, answered: &Value) -> Vec<String> {
        let mut differences = Vec::new();
        let mut unvisited = vec![(String::new(), expected, answered)];
        while let Some((path, expected, answered)) = unvisited.pop() {
            match (expected, answered) {
                (Value::Object(expected), Value::Object(answered)) => {
                    let mut names: Vec<&String> = expected.keys().chain(answered.keys()).collect();
                    names.sort();
                    names.dedup();
                    for name in names {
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
                    for index in 0..length {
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

// One read's C++ answer page by page, with its first page's arguments; a later page adds the `nextCursor`.
pub struct CppPages {
    arguments: Value,
    pages: Vec<Value>,
}

impl CppPages {
    pub fn new(arguments: Value, pages: Vec<Value>) -> CppPages {
        CppPages { arguments, pages }
    }

    pub fn arguments(&self) -> &Value {
        &self.arguments
    }

    // Its pages, which roadmap-service.md §7.4's documented changes leave as the service answers them.
    pub fn pages(&self) -> &[Value] {
        &self.pages
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn differences_are_named_by_their_json_pointer_alone() {
        let expected = json!([{"seq": 23, "tree": {"title": "Learn to sail", "nodes": [{"id": "knots", "status": "none"}],
            "kinds": [{"id": "skill"}]}}]);
        let answered = json!([{"seq": 23, "tree": {"title": "Learn to sail", "nodes": [{"id": "knots", "status": "complete"}],
            "kinds": [{"id": "skill"}, {"id": "theory"}], "guides": []}}, {"seq": 23}]);

        let differences = CppAnswers::find_differences(&expected, &answered);

        assert_eq!(
            differences,
            [
                "/0/tree/guides",
                "/0/tree/kinds/1",
                "/0/tree/nodes/0/status",
                "/1"
            ]
        );
    }
}

use std::collections::BTreeSet;

use product_roadmap::ids::TreeId;
use product_roadmap::reads::reading::TreeRead;
use product_roadmap::records::{Mark, MarkStatus};
use serde_json::{Map, Value, json};
use service_mcp::arguments::Arguments;

use crate::arguments::{Refusal, RoadmapArguments};
use crate::shapes::ProgressField;

// `get_progress`: the caller's own marks on the tree's present steps, in id order.
pub struct GetProgress {
    tree: TreeId,
    fields: BTreeSet<ProgressField>,
}

impl GetProgress {
    pub fn new(arguments: &Arguments<'_>) -> Result<GetProgress, Refusal> {
        let tree = arguments.tree_id()?;
        let fields = arguments.fields("fields", &ProgressField::vocabulary())?;

        Ok(GetProgress {
            tree,
            fields: fields.unwrap_or_else(ProgressField::by_default),
        })
    }

    pub fn tree(&self) -> TreeId {
        self.tree
    }

    pub fn answer(&self, read: &TreeRead) -> Value {
        let completed = read.marked(MarkStatus::Complete);
        let cleared = read.marked(MarkStatus::Unmarked);

        let mut answer = Map::new();
        for &field in &self.fields {
            let marks: Vec<&Mark> = match field {
                ProgressField::Completed => completed.clone(),
                ProgressField::Cleared => cleared.clone(),
                ProgressField::OutOfOrder => {
                    completed.iter().copied().filter(|mark| mark.out_of_order()).collect()
                }
            };
            let ids: Vec<&str> = marks.iter().map(|mark| mark.step().as_str()).collect();
            answer.insert(field.name().to_owned(), json!(ids));
        }
        Value::Object(answer)
    }
}

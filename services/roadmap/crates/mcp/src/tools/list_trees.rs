use product_roadmap::addresses::AppOrigin;
use product_roadmap::ids::FolderId;
use product_roadmap::reads::summaries::{TreeSummaries, TreeSummary};
use serde_json::{Map, Value, json};
use service_mcp::arguments::Arguments;

use crate::arguments::Refusal;

// `list_trees`: the caller's own top-level roadmaps, most recently active first, or those filed in one folder.
pub struct ListTrees {
    folder: Option<String>,
}

impl ListTrees {
    pub const FOLDER_CHARS: usize = 64;

    pub fn new(arguments: &Arguments<'_>) -> Result<ListTrees, Refusal> {
        let folder = arguments.optional_string("folder", Some(ListTrees::FOLDER_CHARS))?;

        Ok(ListTrees {
            folder: folder.map(str::to_owned),
        })
    }

    pub fn answer(&self, summaries: &TreeSummaries, origin: &AppOrigin) -> Result<Value, Refusal> {
        let listed: Vec<&TreeSummary> = match &self.folder {
            None => summaries.summaries().iter().collect(),
            Some(sent) => {
                let no_such_folder = || Refusal::NoSuchFolder {
                    folder: sent.clone(),
                };
                let folder = FolderId::new(sent).map_err(|_| no_such_folder())?;
                summaries.in_folder(folder).ok_or_else(no_such_folder)?
            }
        };

        let mut trees = Vec::new();
        for summary in listed {
            let mut row = Map::new();
            row.insert("id".to_owned(), json!(summary.tree().text()));
            row.insert("title".to_owned(), json!(summary.title()));
            row.insert(
                "url".to_owned(),
                json!(origin.tree_url(summary.tree(), true)),
            );
            row.insert("total".to_owned(), json!(summary.counts().total()));
            row.insert("done".to_owned(), json!(summary.counts().done()));
            row.insert("createdAt".to_owned(), json!(summary.created_at().millis()));
            row.insert("updatedAt".to_owned(), json!(summary.updated_at().millis()));
            if let Some(hue) = summary.dominant_kind() {
                row.insert("dominantKind".to_owned(), json!(hue.name()));
            }
            if let Some(folder) = summary.folder() {
                let shown = json!({"id": folder.id().text(), "name": folder.name().text()});
                row.insert("folder".to_owned(), shown);
            }
            trees.push(Value::Object(row));
        }

        Ok(json!({"trees": trees}))
    }
}

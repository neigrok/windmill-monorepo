use std::collections::BTreeSet;

use product_roadmap::addresses::AppOrigin;
use product_roadmap::ids::TreeId;
use product_roadmap::reads::guides::GuideSource;
use product_roadmap::reads::head::Around;
use product_roadmap::reads::reading::TreeRead;
use product_roadmap::records::Step;
use serde_json::{Map, Value, json};
use service_mcp::arguments::Arguments;

use crate::arguments::{Refusal, RoadmapArguments};
use crate::shapes::{KindField, NodeField, NodePage, NodeView};

// `get_tree`: a roadmap's title, place, guides and legend, with one page of its steps.
pub struct GetTree {
    tree: TreeId,
    fields: BTreeSet<NodeField>,
    kind_fields: BTreeSet<KindField>,
    include_edges: bool,
    include_guides: bool,
    limit: usize,
    cursor: Option<String>,
}

impl GetTree {
    // The most live edges one answer lists whole; past it the answer says how many instead.
    pub const MAX_LISTED_EDGES: usize = 6000;

    pub fn new(arguments: &Arguments<'_>) -> Result<GetTree, Refusal> {
        let tree = arguments.tree_id()?;
        let fields = arguments.fields("fields", &NodeField::vocabulary())?;
        let kind_fields = arguments.fields("kindFields", &KindField::vocabulary())?;
        let include_edges = arguments.optional_bool("includeEdges")?;
        let include_guides = arguments.optional_bool("includeGuides")?;
        let limit = arguments.limit(NodePage::DEFAULT_LIMIT, NodePage::MAX_LIMIT)?;

        Ok(GetTree {
            tree,
            fields: fields.unwrap_or_else(NodeField::read_by_default),
            kind_fields: kind_fields.unwrap_or_else(KindField::by_default),
            include_edges: include_edges.unwrap_or(false),
            include_guides: include_guides.unwrap_or(true),
            limit,
            cursor: arguments.cursor().map(str::to_owned),
        })
    }

    pub fn tree(&self) -> TreeId {
        self.tree
    }

    // The guides show on the first page, where they are asked for.
    pub fn shows_guides(&self) -> bool {
        self.include_guides && self.cursor.is_none()
    }

    // The owner's guides come from every roadmap that opens the tree, so an answer showing them reads past it.
    pub fn around(&self) -> Around {
        if self.shows_guides() {
            return Around::Account;
        }

        Around::Tree
    }

    pub fn answer(&self, read: &TreeRead, origin: &AppOrigin) -> Result<Value, Refusal> {
        let graph = read.graph();
        let steps: Vec<&Step> = graph.steps().to_vec();
        let page = NodePage::new(&steps, self.limit, self.cursor.as_deref())?;
        let nodes = NodeView::new(read, &graph, self.fields.clone(), origin);

        let kinds: Vec<Value> = read
            .roadmap()
            .present_kinds()
            .into_iter()
            .map(|kind| KindField::shown(kind, &self.kind_fields))
            .collect();
        let path: Vec<Value> = read
            .path()
            .into_iter()
            .map(|parent| {
                json!({
                    "tree": parent.tree().text(),
                    "step": parent.step().as_str(),
                    "title": read.account().title(parent.tree()).unwrap_or(""),
                })
            })
            .collect();
        let parent = match read.path().last() {
            Some(parent) => json!({"tree": parent.tree().text(), "step": parent.step().as_str()}),
            None => Value::Null,
        };
        let guide = read.roadmap().meta().map_or("", |meta| meta.guide());

        let mut tree = Map::new();
        tree.insert("id".to_owned(), json!(self.tree.text()));
        tree.insert("title".to_owned(), json!(read.title()));
        tree.insert(
            "url".to_owned(),
            json!(origin.tree_url(self.tree, read.is_owned())),
        );
        tree.insert("root".to_owned(), json!(read.root().text()));
        tree.insert("parent".to_owned(), parent);
        tree.insert("depth".to_owned(), json!(path.len()));
        tree.insert("path".to_owned(), Value::Array(path));
        tree.insert(
            "guide".to_owned(),
            json!({"text": guide, "yours": read.guide_is_own()}),
        );
        tree.insert("kinds".to_owned(), Value::Array(kinds));

        if self.shows_guides() {
            let guides: Vec<Value> = read
                .guides()
                .into_iter()
                .map(|guide| match guide.source() {
                    GuideSource::Roadmap(tree) => json!({
                        "treeId": tree.text(),
                        "title": guide.title(),
                        "text": guide.text(),
                        "yours": guide.own(),
                    }),
                    GuideSource::Folder(folder) => json!({
                        "folderId": folder.text(),
                        "title": guide.title(),
                        "text": guide.text(),
                        "yours": guide.own(),
                    }),
                })
                .collect();
            tree.insert("guides".to_owned(), Value::Array(guides));
        }

        let shown = page.shown(&steps, &nodes);

        let mut answer = Map::new();
        answer.insert("seq".to_owned(), json!(read.seq().value()));
        answer.insert("count".to_owned(), json!(steps.len()));
        if let Some(cursor) = shown.next_cursor() {
            answer.insert("nextCursor".to_owned(), json!(cursor));
        }
        if let Some(bytes) = shown.bytes() {
            answer.insert("pageBytes".to_owned(), json!(bytes));
        }
        tree.insert("nodes".to_owned(), Value::Array(shown.into_nodes()));
        answer.insert("tree".to_owned(), Value::Object(tree));

        if self.include_edges {
            let listed: usize = steps.iter().map(|step| graph.followed(step.id()).len()).sum();
            match listed > Self::MAX_LISTED_EDGES {
                false => {
                    let edges: Vec<Value> = steps
                        .iter()
                        .flat_map(|step| {
                            graph.followed(step.id()).into_iter().map(|followed| {
                                json!({"from": followed.step().id().as_str(), "to": step.id().as_str()})
                            })
                        })
                        .collect();
                    answer.insert("edges".to_owned(), Value::Array(edges));
                }
                true => {
                    let omitted = format!(
                        "this tree holds {listed} live edges, past the {} one reply lists — page get_tree with fields \
                         [\"id\", \"prerequisites\"] instead.",
                        Self::MAX_LISTED_EDGES
                    );
                    answer.insert("edgesOmitted".to_owned(), json!(omitted));
                }
            }
        }

        Ok(Value::Object(answer))
    }
}

#[cfg(test)]
mod tests {
    use product_roadmap::account::Account;
    use product_roadmap::folders::{Folder, FolderName, Folders};
    use product_roadmap::ids::{AccountId, FolderId, TreeSeq};
    use product_roadmap::plans::planned::{Caller, Grant};
    use product_roadmap::records::{Meta, Tree};
    use product_roadmap::roadmap::Roadmap;
    use product_roadmap::time::RecordStamp;

    use super::*;

    #[test]
    fn a_filed_roadmaps_folder_guide_is_listed_by_its_folder_and_names_no_tree() {
        let home = TreeId::new("t_0000000000000001").unwrap();
        let folder = FolderId::new("f_0000000000000001").unwrap();
        let meta = Meta::new("Big roadmap".to_owned()).with_guide("Big guide".to_owned());
        let roadmap =
            Roadmap::new(home, Some(meta), vec![], vec![], vec![], vec![], vec![]).unwrap();
        let big_folder = Folder::new(
            folder,
            RecordStamp::Unstamped,
            FolderName::new("Big folder"),
        )
        .with_guide("Folder guide".to_owned());
        let account = Account::new(
            AccountId::new("john-doe"),
            vec![Tree::new(home, None).with_folder(Some(folder))],
            vec![roadmap],
        )
        .unwrap()
        .with_folders(Folders::new(vec![big_folder]).unwrap());

        let owner = Caller::new(AccountId::new("john-doe"), &[Grant::Read]);
        let read = TreeRead::new(account, &owner, home, TreeSeq::new(1)).unwrap();
        let sent = json!({"treeId": "t_0000000000000001"});
        let call = GetTree::new(&Arguments::new(&sent).unwrap()).unwrap();
        let answer = call.answer(&read, &AppOrigin::new("https://app.example")).unwrap();

        assert_eq!(
            answer["tree"]["guides"],
            json!([
                {"folderId": "f_0000000000000001", "title": "Big folder", "text": "Folder guide", "yours": true},
                {"treeId": "t_0000000000000001", "title": "Big roadmap", "text": "Big guide", "yours": true},
            ])
        );
    }
}

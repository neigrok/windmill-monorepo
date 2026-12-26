use std::collections::BTreeSet;

use product_roadmap::addresses::AppOrigin;
use product_roadmap::ids::TreeId;
use product_roadmap::reads::reading::TreeRead;
use serde_json::{Value, json};
use service_mcp::arguments::Arguments;

use crate::arguments::{Refusal, RoadmapArguments};
use crate::shapes::{NodeField, NodeView};

// `get_nodes`: the steps asked for by id, in the order asked, and the ids the tree does not hold.
pub struct GetNodes {
    tree: TreeId,
    ids: Vec<String>,
    fields: BTreeSet<NodeField>,
}

impl GetNodes {
    pub const MAX_IDS: usize = 200;
    pub const BYTE_BUDGET: usize = 256 * 1024;

    pub fn new(arguments: &Arguments<'_>) -> Result<GetNodes, Refusal> {
        let tree = arguments.tree_id()?;
        let ids = arguments.node_ids(Self::MAX_IDS)?;
        let fields = arguments.fields("fields", &NodeField::vocabulary())?;

        Ok(GetNodes {
            tree,
            ids: ids.into_iter().map(str::to_owned).collect(),
            fields: fields.unwrap_or_else(NodeField::got_by_default),
        })
    }

    pub fn tree(&self) -> TreeId {
        self.tree
    }

    // The steps asked for that the tree holds, in the order asked; `Endpoint::call` holds the answer to `BYTE_BUDGET`.
    pub fn answer(&self, read: &TreeRead, origin: &AppOrigin) -> Value {
        let graph = read.graph();
        let nodes = NodeView::new(read, &graph, self.fields.clone(), origin);

        let mut shown = Vec::new();
        let mut missing = Vec::new();
        for id in &self.ids {
            match graph.steps().iter().find(|step| step.id().as_str() == id) {
                Some(step) => shown.push(nodes.shown(step)),
                None => missing.push(id.as_str()),
            }
        }

        json!({
            "treeId": self.tree.text(),
            "seq": read.seq().value(),
            "nodes": shown,
            "missingNodeIds": missing,
        })
    }
}

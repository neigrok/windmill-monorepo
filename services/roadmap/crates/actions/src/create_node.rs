use std::collections::BTreeSet;

use product_roadmap::account::Account;
use product_roadmap::errors::PlanError;
use product_roadmap::ids::TreeId;
use product_roadmap::plans::create_node::{self, NewNode, NodeCreated};
use product_roadmap::plans::planned::{Caller, Planned};
use product_roadmap::plans::pointers::Opens;

use crate::edits::{EditRead, TreeEdit};

// Adds one node to a tree, and to its owner's overlay the pointer to what it opens.
pub struct CreateNode {
    tree: TreeId,
    node: NewNode,
}

impl CreateNode {
    pub fn new(tree: TreeId, node: NewNode) -> Self {
        Self { tree, node }
    }
}

impl TreeEdit for CreateNode {
    type Receipt = NodeCreated;

    const CALL: &'static str = "create_node";

    const READ: EditRead = EditRead::Tree;

    fn tree(&self) -> TreeId {
        self.tree
    }

    fn opening(&self) -> BTreeSet<TreeId> {
        self.node.opens().and_then(Opens::tree).into_iter().collect()
    }

    fn plan(&self, account: Account, caller: &Caller) -> Result<Planned<NodeCreated>, PlanError> {
        create_node::plan(account, caller, self.tree, &self.node)
    }
}

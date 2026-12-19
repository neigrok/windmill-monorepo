use std::collections::BTreeSet;

use domain::account::Account;
use domain::errors::PlanError;
use domain::ids::TreeId;
use domain::plans::create_node::{self, NewNode, NodeCreated};
use domain::plans::planned::{Caller, Planned};
use domain::plans::pointers::Opens;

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

use std::collections::BTreeSet;

use domain::account::Account;
use domain::errors::PlanError;
use domain::ids::TreeId;
use domain::plans::delete_node::{self, Deletion, NodesDeleted};
use domain::plans::planned::{Caller, Planned};

use crate::edits::{EditRead, TreeEdit};

// Kills a tree's steps, with their edges where asked, and clears its owner's marks on them.
pub struct DeleteNode {
    tree: TreeId,
    deletion: Deletion,
}

impl DeleteNode {
    pub fn new(tree: TreeId, deletion: Deletion) -> Self {
        Self { tree, deletion }
    }
}

impl TreeEdit for DeleteNode {
    type Receipt = NodesDeleted;

    const CALL: &'static str = "delete_node";

    const READ: EditRead = EditRead::Tree;

    fn tree(&self) -> TreeId {
        self.tree
    }

    fn opening(&self) -> BTreeSet<TreeId> {
        BTreeSet::new()
    }

    fn plan(&self, account: Account, caller: &Caller) -> Result<Planned<NodesDeleted>, PlanError> {
        delete_node::plan(account, caller, self.tree, &self.deletion)
    }
}

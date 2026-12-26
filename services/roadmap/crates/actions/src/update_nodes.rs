use std::collections::BTreeSet;

use product_roadmap::account::Account;
use product_roadmap::errors::PlanError;
use product_roadmap::ids::TreeId;
use product_roadmap::plans::planned::{Caller, Planned};
use product_roadmap::plans::pointers::Opens;
use product_roadmap::plans::update_nodes::{self, NodeEdit, NodeEdits, NodesUpdated};

use crate::edits::{EditRead, TreeEdit};

// Edits a tree's steps and its caller's marks; rows that only mark write his overlay alone, as a reader may.
pub struct UpdateNodes {
    tree: TreeId,
    edits: NodeEdits,
}

impl UpdateNodes {
    pub fn new(tree: TreeId, edits: NodeEdits) -> Self {
        Self { tree, edits }
    }
}

impl TreeEdit for UpdateNodes {
    type Receipt = NodesUpdated;

    const CALL: &'static str = "update_nodes";

    const READ: EditRead = EditRead::Tree;

    fn tree(&self) -> TreeId {
        self.tree
    }

    fn opening(&self) -> BTreeSet<TreeId> {
        let opened = self.edits.edits().iter().filter_map(NodeEdit::opens);
        opened.filter_map(Opens::tree).collect()
    }

    fn plan(&self, account: Account, caller: &Caller) -> Result<Planned<NodesUpdated>, PlanError> {
        update_nodes::plan(account, caller, self.tree, &self.edits)
    }
}

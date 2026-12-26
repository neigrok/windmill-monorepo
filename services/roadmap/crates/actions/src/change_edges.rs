use std::collections::BTreeSet;

use product_roadmap::account::Account;
use product_roadmap::errors::PlanError;
use product_roadmap::ids::TreeId;
use product_roadmap::plans::change_edges::{self, EdgeChanges, EdgesChanged};
use product_roadmap::plans::planned::{Caller, Planned};

use crate::edits::{EditRead, TreeEdit};

// Adds and removes a tree's edges, which live in the tree alone.
pub struct ChangeEdges {
    tree: TreeId,
    changes: EdgeChanges,
}

impl ChangeEdges {
    pub fn new(tree: TreeId, changes: EdgeChanges) -> Self {
        Self { tree, changes }
    }
}

impl TreeEdit for ChangeEdges {
    type Receipt = EdgesChanged;

    const CALL: &'static str = "change_edges";

    const READ: EditRead = EditRead::Tree;

    fn tree(&self) -> TreeId {
        self.tree
    }

    fn opening(&self) -> BTreeSet<TreeId> {
        BTreeSet::new()
    }

    fn plan(&self, account: Account, caller: &Caller) -> Result<Planned<EdgesChanged>, PlanError> {
        change_edges::plan(account, caller, self.tree, &self.changes)
    }
}

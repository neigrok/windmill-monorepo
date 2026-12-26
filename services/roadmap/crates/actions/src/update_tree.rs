use std::collections::BTreeSet;

use product_roadmap::account::Account;
use product_roadmap::errors::PlanError;
use product_roadmap::ids::TreeId;
use product_roadmap::plans::planned::{Caller, Planned};
use product_roadmap::plans::update_tree::{self, TreeEdit as TreeChange, TreeUpdated};

use crate::edits::{EditRead, TreeEdit};

// Renames a roadmap, sets its guide or files it in a folder; a subtree's title is its holder step's label.
pub struct UpdateTree {
    tree: TreeId,
    change: TreeChange,
}

impl UpdateTree {
    pub fn new(tree: TreeId, change: TreeChange) -> Self {
        Self { tree, change }
    }
}

impl TreeEdit for UpdateTree {
    type Receipt = TreeUpdated;

    const CALL: &'static str = "update_tree";

    const READ: EditRead = EditRead::TreeAndFolders;

    fn tree(&self) -> TreeId {
        self.tree
    }

    fn opening(&self) -> BTreeSet<TreeId> {
        BTreeSet::new()
    }

    fn plan(&self, account: Account, caller: &Caller) -> Result<Planned<TreeUpdated>, PlanError> {
        update_tree::plan(account, caller, self.tree, &self.change)
    }
}

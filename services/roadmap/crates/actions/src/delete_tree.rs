use std::collections::BTreeSet;

use product_roadmap::account::Account;
use product_roadmap::errors::PlanError;
use product_roadmap::ids::TreeId;
use product_roadmap::plans::delete_tree::{self, RoadmapRemoval};
use product_roadmap::plans::planned::{Caller, Planned};

use crate::edits::{EditRead, TreeEdit};

// Deletes a root roadmap, every subtree under it and the steps of the owner's other roadmaps that open them.
pub struct DeleteTree {
    tree: TreeId,
}

impl DeleteTree {
    pub fn new(tree: TreeId) -> Self {
        Self { tree }
    }
}

impl TreeEdit for DeleteTree {
    type Receipt = RoadmapRemoval;

    const CALL: &'static str = "delete_tree";

    const READ: EditRead = EditRead::CountingRoots;

    fn tree(&self) -> TreeId {
        self.tree
    }

    fn opening(&self) -> BTreeSet<TreeId> {
        BTreeSet::new()
    }

    fn plan(
        &self,
        account: Account,
        caller: &Caller,
    ) -> Result<Planned<RoadmapRemoval>, PlanError> {
        delete_tree::plan(account, caller, self.tree)
    }
}

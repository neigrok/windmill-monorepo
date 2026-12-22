use std::collections::BTreeSet;

use domain::account::Account;
use domain::errors::PlanError;
use domain::ids::TreeId;
use domain::plans::delete_tree::{self, RoadmapRemoval};
use domain::plans::planned::{Caller, Planned};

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

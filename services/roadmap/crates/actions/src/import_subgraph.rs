use std::collections::BTreeSet;

use product_roadmap::account::Account;
use product_roadmap::errors::PlanError;
use product_roadmap::ids::TreeId;
use product_roadmap::plans::import_subgraph::{self, Graft, GraftNode, Grafted};
use product_roadmap::plans::planned::{Caller, Planned};
use product_roadmap::plans::pointers::Opens;

use crate::edits::{EditRead, TreeEdit};

// Grafts many steps, their edges and legend kinds onto a tree by id, with its owner's marks and pointers on them.
pub struct ImportSubgraph {
    tree: TreeId,
    graft: Graft,
}

impl ImportSubgraph {
    pub fn new(tree: TreeId, graft: Graft) -> Self {
        Self { tree, graft }
    }

    pub fn graft(&self) -> &Graft {
        &self.graft
    }
}

impl TreeEdit for ImportSubgraph {
    type Receipt = Grafted;

    const CALL: &'static str = "import_subgraph";

    const READ: EditRead = EditRead::Tree;

    fn tree(&self) -> TreeId {
        self.tree
    }

    fn opening(&self) -> BTreeSet<TreeId> {
        let opened = self.graft.nodes().iter().filter_map(GraftNode::opens);
        opened.filter_map(Opens::tree).collect()
    }

    fn plan(&self, account: Account, caller: &Caller) -> Result<Planned<Grafted>, PlanError> {
        import_subgraph::plan(account, caller, self.tree, &self.graft)
    }
}

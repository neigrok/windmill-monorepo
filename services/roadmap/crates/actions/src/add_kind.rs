use std::collections::BTreeSet;

use product_roadmap::account::Account;
use product_roadmap::errors::PlanError;
use product_roadmap::ids::TreeId;
use product_roadmap::plans::add_kind::{self, KindAdded};
use product_roadmap::plans::planned::{Caller, Planned, SentKind};

use crate::edits::{EditRead, TreeEdit};

// Adds one kind to a tree's legend, or brings back one the legend held and removed.
pub struct AddKind {
    tree: TreeId,
    kind: SentKind,
}

impl AddKind {
    pub fn new(tree: TreeId, kind: SentKind) -> Self {
        Self { tree, kind }
    }
}

impl TreeEdit for AddKind {
    type Receipt = KindAdded;

    const CALL: &'static str = "add_kind";

    const READ: EditRead = EditRead::Tree;

    fn tree(&self) -> TreeId {
        self.tree
    }

    fn opening(&self) -> BTreeSet<TreeId> {
        BTreeSet::new()
    }

    fn plan(&self, account: Account, caller: &Caller) -> Result<Planned<KindAdded>, PlanError> {
        add_kind::plan(account, caller, self.tree, &self.kind)
    }
}

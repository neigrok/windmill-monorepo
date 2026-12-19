use std::collections::BTreeSet;

use domain::account::Account;
use domain::errors::PlanError;
use domain::ids::TreeId;
use domain::plans::add_kind::{self, KindAdded};
use domain::plans::planned::{Caller, Planned, SentKind};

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

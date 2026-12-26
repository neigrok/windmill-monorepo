use std::collections::BTreeSet;

use product_roadmap::account::Account;
use product_roadmap::errors::PlanError;
use product_roadmap::ids::{KindId, TreeId};
use product_roadmap::plans::planned::{Caller, Planned};
use product_roadmap::plans::remove_kind::{self, KindRemoved};

use crate::edits::{EditRead, TreeEdit};

// Removes a kind no step wears from a tree's legend.
pub struct RemoveKind {
    tree: TreeId,
    kind: KindId,
}

impl RemoveKind {
    pub fn new(tree: TreeId, kind: KindId) -> Self {
        Self { tree, kind }
    }
}

impl TreeEdit for RemoveKind {
    type Receipt = KindRemoved;

    const CALL: &'static str = "remove_kind";

    const READ: EditRead = EditRead::Tree;

    fn tree(&self) -> TreeId {
        self.tree
    }

    fn opening(&self) -> BTreeSet<TreeId> {
        BTreeSet::new()
    }

    fn plan(&self, account: Account, caller: &Caller) -> Result<Planned<KindRemoved>, PlanError> {
        remove_kind::plan(account, caller, self.tree, &self.kind)
    }
}

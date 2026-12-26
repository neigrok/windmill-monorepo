use std::collections::BTreeSet;

use product_roadmap::account::Account;
use product_roadmap::errors::PlanError;
use product_roadmap::ids::TreeId;
use product_roadmap::plans::planned::{Caller, Planned};
use product_roadmap::plans::update_kind::{self, KindEdit, KindUpdated};

use crate::edits::{EditRead, TreeEdit};

// Changes a living kind's label, description or hue; a new hue repaints the steps that wore the old one.
pub struct UpdateKind {
    tree: TreeId,
    edit: KindEdit,
}

impl UpdateKind {
    pub fn new(tree: TreeId, edit: KindEdit) -> Self {
        Self { tree, edit }
    }
}

impl TreeEdit for UpdateKind {
    type Receipt = KindUpdated;

    const CALL: &'static str = "update_kind";

    const READ: EditRead = EditRead::Tree;

    fn tree(&self) -> TreeId {
        self.tree
    }

    fn opening(&self) -> BTreeSet<TreeId> {
        BTreeSet::new()
    }

    fn plan(&self, account: Account, caller: &Caller) -> Result<Planned<KindUpdated>, PlanError> {
        update_kind::plan(account, caller, self.tree, &self.edit)
    }
}

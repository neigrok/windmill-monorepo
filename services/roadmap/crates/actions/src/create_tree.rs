use domain::account::Account;
use domain::errors::PlanError;
use domain::ids::IdSeed;
use domain::plans::create_tree::{self, NewTree, TreeCreated};
use domain::plans::planned::{Caller, Planned};

use crate::edits::AccountEdit;

// Makes a top-level roadmap of the caller's, with its legend and, where asked, in one of his folders.
pub struct CreateTree {
    tree: NewTree,
}

impl CreateTree {
    pub fn new(tree: NewTree) -> Self {
        Self { tree }
    }
}

impl AccountEdit for CreateTree {
    type Receipt = TreeCreated;

    const CALL: &'static str = "create_tree";

    fn plan(
        &self,
        account: Account,
        caller: &Caller,
        seed: &IdSeed,
    ) -> Result<Planned<TreeCreated>, PlanError> {
        create_tree::plan(account, &caller.grants(), seed, &self.tree)
    }
}

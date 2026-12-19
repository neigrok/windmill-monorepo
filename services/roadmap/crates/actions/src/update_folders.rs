use domain::account::Account;
use domain::errors::PlanError;
use domain::ids::IdSeed;
use domain::plans::planned::{Caller, Planned};
use domain::plans::update_folders::{self, FolderAnswer, FolderRows};

use crate::edits::AccountEdit;

// Makes, renames, re-guides, fills, deletes and ungroups the caller's folders, row by row on what the rows before left.
pub struct UpdateFolders {
    rows: FolderRows,
}

impl UpdateFolders {
    pub fn new(rows: FolderRows) -> Self {
        Self { rows }
    }
}

impl AccountEdit for UpdateFolders {
    type Receipt = Vec<FolderAnswer>;

    const CALL: &'static str = "update_folders";

    fn plan(
        &self,
        account: Account,
        caller: &Caller,
        seed: &IdSeed,
    ) -> Result<Planned<Vec<FolderAnswer>>, PlanError> {
        update_folders::plan(account, &caller.grants(), seed, &self.rows)
    }
}

use domain::account::{Account, AccountId, DisplayName};
use domain::batch::Batch;

use crate::action::{Action, AttemptError, Workbench};

pub struct Renaming {
    pub account: AccountId,
    pub name: DisplayName,
}

pub struct RenameAccount {
    workbench: Workbench,
}

impl RenameAccount {
    pub fn new(workbench: Workbench) -> Self {
        Self { workbench }
    }
}

impl Action for RenameAccount {
    type Input = Renaming;
    // None where the account went meanwhile.
    type Outcome = Option<Account>;

    async fn attempt(&self, renaming: &Renaming) -> Result<Option<Account>, AttemptError> {
        let database = &self.workbench.database;
        let Some(account) = database.accounts().find(renaming.account).await? else {
            return Ok(None);
        };

        let renamed = account.renamed(renaming.name.clone());
        let mut batch = Batch::new();
        batch.save_named_account(renamed.clone());
        database.commit(&batch, self.workbench.clock.now()).await?;

        Ok(Some(renamed))
    }
}

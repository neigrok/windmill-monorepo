use std::sync::Arc;

use domain::account::{Account, Owners};
use domain::membership::Standing;

use crate::action::{Action, AttemptError, Workbench};

// Whether an account holds Windmill One now, by our own copy, so the answer is the same while the ledger is away.
pub struct ReadStanding {
    workbench: Workbench,
    owners: Arc<Owners>,
}

impl ReadStanding {
    pub fn new(workbench: Workbench, owners: Arc<Owners>) -> Self {
        Self { workbench, owners }
    }
}

impl Action for ReadStanding {
    type Input = Account;
    type Outcome = Standing;

    async fn attempt(&self, account: &Account) -> Result<Standing, AttemptError> {
        let entitlement = self.workbench.database.entitlements().find(account.id()).await?;

        let is_owner = self.owners.contains(account.email());
        Ok(Standing::new(
            is_owner,
            entitlement,
            self.workbench.clock.now(),
        ))
    }
}

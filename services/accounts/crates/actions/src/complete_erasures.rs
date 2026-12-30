use domain::account::{AccountId, Welcome};
use domain::batch::Batch;
use domain::owed_call::CallKind;

use crate::action::{Action, AttemptError, Workbench};

// Erases the accounts every product service has erased, with all that is kept of them here. Its address is then free.
pub struct CompleteErasures {
    workbench: Workbench,
}

impl CompleteErasures {
    const MOST_AT_ONCE: i64 = 20;

    pub fn new(workbench: Workbench) -> Self {
        Self { workbench }
    }
}

impl Action for CompleteErasures {
    type Input = ();
    // The accounts erased.
    type Outcome = usize;

    async fn attempt(&self, _: &()) -> Result<usize, AttemptError> {
        let database = &self.workbench.database;
        let calls = database.owed_calls();
        let heard = calls.find_heard(CallKind::EraseAccount, Self::MOST_AT_ONCE).await?;
        if heard.is_empty() {
            return Ok(0);
        }

        let ids: Vec<AccountId> = heard.iter().filter_map(|call| call.account()).collect();
        let accounts = database.accounts().find_all(&ids).await?;

        let now = self.workbench.clock.now();
        let mut batch = Batch::new();
        for account in accounts {
            match account.welcomed(now) {
                Welcome::Erasing(account) => batch.erase_account(account),
                Welcome::Standing(_) | Welcome::Revived(_) => {}
            }
        }
        for call in heard {
            batch.remove_call(call);
        }
        database.commit(&batch, now).await?;

        Ok(batch.erased_accounts().len())
    }
}

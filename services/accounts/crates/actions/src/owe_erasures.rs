use domain::batch::Batch;
use domain::owed::Owing;

use crate::action::{Action, AttemptError, Workbench};

// Owes the product services the erasure of the accounts whose close has become final.
pub struct OweErasures {
    workbench: Workbench,
}

impl OweErasures {
    const MOST_AT_ONCE: i64 = 100;

    pub fn new(workbench: Workbench) -> Self {
        Self { workbench }
    }
}

impl Action for OweErasures {
    type Input = ();
    type Outcome = ();

    async fn attempt(&self, _: &()) -> Result<(), AttemptError> {
        let database = &self.workbench.database;
        let now = self.workbench.clock.now();
        let owed = database.owed_calls().find_owed_erasures().await?;
        let closed = database.accounts().find_final(now, &owed, Self::MOST_AT_ONCE).await?;

        let mut batch = Batch::new();
        for account in closed {
            batch.owe(Owing::AccountEnded {
                account: account.id(),
            });
        }
        database.commit(&batch, now).await?;
        Ok(())
    }
}

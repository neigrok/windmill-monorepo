use domain::batch::Batch;
use domain::owed_unbind::OwedUnbind;

use crate::action::{Action, AttemptError, Workbench};

pub struct AnsweredUnbind {
    pub unbind: OwedUnbind,
    pub is_done: bool,
}

// Writes what the ledger answered. An unbind that moved meanwhile was settled by whoever moved it.
pub struct SettleUnbind {
    workbench: Workbench,
}

impl SettleUnbind {
    pub fn new(workbench: Workbench) -> Self {
        Self { workbench }
    }
}

impl Action for SettleUnbind {
    type Input = AnsweredUnbind;
    type Outcome = ();

    async fn attempt(&self, answered: &AnsweredUnbind) -> Result<(), AttemptError> {
        let database = &self.workbench.database;
        let standing = database.owed_unbinds().find(answered.unbind.account()).await?;
        let Some(standing) = standing.filter(|standing| *standing == answered.unbind) else {
            return Ok(());
        };

        let now = self.workbench.clock.now();
        let mut batch = Batch::new();
        if answered.is_done {
            batch.remove_unbind(standing);
        } else {
            batch.save_unbind(standing.refused(now));
        }
        database.commit(&batch, now).await?;
        Ok(())
    }
}

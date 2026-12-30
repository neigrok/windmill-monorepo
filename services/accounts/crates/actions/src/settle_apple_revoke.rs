use domain::apple_revoke::{AppleRevoke, RevokeAnswer};
use domain::batch::Batch;

use crate::action::{Action, AttemptError, Workbench};

pub struct AnsweredRevoke {
    pub revoke: AppleRevoke,
    pub answer: RevokeAnswer,
}

// Writes what Apple answered. A revoke that moved meanwhile was settled by whoever moved it.
pub struct SettleAppleRevoke {
    workbench: Workbench,
}

impl SettleAppleRevoke {
    pub fn new(workbench: Workbench) -> Self {
        Self { workbench }
    }
}

impl Action for SettleAppleRevoke {
    type Input = AnsweredRevoke;
    type Outcome = ();

    async fn attempt(&self, answered: &AnsweredRevoke) -> Result<(), AttemptError> {
        let database = &self.workbench.database;
        let standing = database.apple_revokes().find(answered.revoke.id()).await?;
        let Some(standing) = standing.filter(|standing| *standing == answered.revoke) else {
            return Ok(());
        };

        let now = self.workbench.clock.now();
        let mut batch = Batch::new();
        match standing.clone().settle(answered.answer, now) {
            Some(owed) => batch.save_apple_revoke(owed),
            None => batch.remove_apple_revoke(standing),
        }
        database.commit(&batch, now).await?;
        Ok(())
    }
}

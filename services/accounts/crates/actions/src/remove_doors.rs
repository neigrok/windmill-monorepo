use domain::account::AccountId;
use domain::batch::Batch;
use domain::door::Provider;

use crate::action::{Action, AttemptError, Workbench};

pub struct DoorsToRemove {
    pub account: AccountId,
    pub provider: Provider,
}

// Whether there was a door to remove. The account and its sessions stay, and the mail still opens it.
pub struct RemoveDoors {
    workbench: Workbench,
}

impl RemoveDoors {
    pub fn new(workbench: Workbench) -> Self {
        Self { workbench }
    }
}

impl Action for RemoveDoors {
    type Input = DoorsToRemove;
    type Outcome = bool;

    async fn attempt(&self, request: &DoorsToRemove) -> Result<bool, AttemptError> {
        let database = &self.workbench.database;
        let doors = database.doors().find_by_account(request.account).await?;

        let mut batch = Batch::new();
        for door in doors.into_iter().filter(|door| door.provider() == request.provider) {
            batch.remove_door(door);
        }
        if batch.removed_doors().is_empty() {
            return Ok(false);
        }

        database.commit(&batch, self.workbench.clock.now()).await?;
        Ok(true)
    }
}

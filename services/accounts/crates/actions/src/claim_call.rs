use domain::batch::Batch;
use domain::owed_call::OwedCall;

use crate::action::{Action, AttemptError, Workbench};

// Takes a call to tell it, for as long as that may last. None where it moved since it was read.
pub struct ClaimCall {
    workbench: Workbench,
}

impl ClaimCall {
    pub fn new(workbench: Workbench) -> Self {
        Self { workbench }
    }
}

impl Action for ClaimCall {
    type Input = OwedCall;
    type Outcome = Option<OwedCall>;

    async fn attempt(&self, call: &OwedCall) -> Result<Option<OwedCall>, AttemptError> {
        let database = &self.workbench.database;
        let standing = database.owed_calls().find(call.id()).await?;
        let Some(standing) = standing.filter(|standing| standing == call) else {
            return Ok(None);
        };

        let now = self.workbench.clock.now();
        let claimed = standing.claimed(now);
        let mut batch = Batch::new();
        batch.save_call(claimed.clone());
        database.commit(&batch, now).await?;

        Ok(Some(claimed.as_saved()))
    }
}

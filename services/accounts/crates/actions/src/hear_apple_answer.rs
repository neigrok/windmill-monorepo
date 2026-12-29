use domain::apple_walk::AppleWalk;
use domain::batch::Batch;
use domain::secrets::Digest;

use crate::action::{Action, AttemptError, Workbench};

// Takes the state Apple brought back, before anything is asked on its word, so that a walk has one answer.
pub struct HearAppleAnswer {
    workbench: Workbench,
}

impl HearAppleAnswer {
    pub fn new(workbench: Workbench) -> Self {
        Self { workbench }
    }
}

impl Action for HearAppleAnswer {
    type Input = Digest;
    // None where no walk waits for an answer by that state.
    type Outcome = Option<AppleWalk>;

    async fn attempt(&self, state: &Digest) -> Result<Option<AppleWalk>, AttemptError> {
        let database = &self.workbench.database;
        let now = self.workbench.clock.now();
        let walk = database.apple_walks().find(state).await?;
        let Some(heard) = walk.and_then(|walk| walk.heard(now)) else {
            return Ok(None);
        };

        let mut batch = Batch::new();
        batch.save_walk(heard.clone());
        database.commit(&batch, now).await?;
        Ok(Some(heard))
    }
}

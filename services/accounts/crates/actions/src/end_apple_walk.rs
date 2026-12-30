use domain::batch::Batch;
use domain::door::Identity;
use domain::secrets::Digest;

use crate::action::{Action, AttemptError, Workbench};

pub struct WalkReturn {
    pub code: Digest,
    pub verifier: Digest,
}

// Gives the app whom Apple named, once. A code brought without its verifier is a stranger's, and leaves the walk as it was.
pub struct EndAppleWalk {
    workbench: Workbench,
}

impl EndAppleWalk {
    pub fn new(workbench: Workbench) -> Self {
        Self { workbench }
    }
}

impl Action for EndAppleWalk {
    type Input = WalkReturn;
    type Outcome = Option<Identity>;

    async fn attempt(&self, brought: &WalkReturn) -> Result<Option<Identity>, AttemptError> {
        let database = &self.workbench.database;
        let now = self.workbench.clock.now();
        let Some(walk) = database.apple_walks().find_by_code(&brought.code).await? else {
            return Ok(None);
        };
        let Some(identity) = walk.identity(&brought.verifier, now).cloned() else {
            return Ok(None);
        };

        let mut batch = Batch::new();
        batch.remove_walk(walk);
        database.commit(&batch, now).await?;
        Ok(Some(identity))
    }
}

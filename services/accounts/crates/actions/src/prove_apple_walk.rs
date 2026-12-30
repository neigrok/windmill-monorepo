use domain::batch::Batch;
use domain::door::Identity;
use domain::secrets::{Digest, Token};

use crate::action::{Action, AttemptError, Workbench};

pub struct WalkProof {
    pub state: Digest,
    pub identity: Identity,
}

// Keeps whom Apple named under a code, which the browser carries to the app.
pub struct ProveAppleWalk {
    workbench: Workbench,
}

impl ProveAppleWalk {
    pub fn new(workbench: Workbench) -> Self {
        Self { workbench }
    }
}

impl Action for ProveAppleWalk {
    type Input = WalkProof;
    // None where the walk ran out while Apple was asked.
    type Outcome = Option<Token>;

    async fn attempt(&self, proof: &WalkProof) -> Result<Option<Token>, AttemptError> {
        let database = &self.workbench.database;
        let now = self.workbench.clock.now();
        let code = self.workbench.mint.token();
        let walk = database.apple_walks().find(&proof.state).await?;
        let proven = walk.and_then(|walk| walk.proven(code.digest(), proof.identity.clone(), now));
        let Some(proven) = proven else {
            return Ok(None);
        };

        let mut batch = Batch::new();
        batch.save_walk(proven);
        database.commit(&batch, now).await?;
        Ok(Some(code))
    }
}

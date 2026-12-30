use domain::apple_walk::AppleWalk;
use domain::batch::Batch;
use domain::secrets::{Digest, Token};

use crate::action::{Action, AttemptError, Workbench};

pub struct BegunWalk {
    // Apple brings it back beside its answer.
    pub state: Token,
    pub nonce: Token,
}

pub struct BeginAppleWalk {
    workbench: Workbench,
}

impl BeginAppleWalk {
    pub fn new(workbench: Workbench) -> Self {
        Self { workbench }
    }
}

impl Action for BeginAppleWalk {
    // Of the verifier, which the app keeps to itself.
    type Input = Digest;
    type Outcome = BegunWalk;

    async fn attempt(&self, verifier: &Digest) -> Result<BegunWalk, AttemptError> {
        let now = self.workbench.clock.now();
        let state = self.workbench.mint.token();
        let nonce = self.workbench.mint.token();
        let walk = AppleWalk::new(state.digest(), verifier.clone(), nonce.digest(), now);

        let mut batch = Batch::new();
        batch.save_walk(walk);
        self.workbench.database.commit(&batch, now).await?;

        Ok(BegunWalk { state, nonce })
    }
}

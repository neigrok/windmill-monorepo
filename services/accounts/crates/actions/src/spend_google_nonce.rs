use domain::batch::Batch;
use domain::challenge::Signer;
use domain::secrets::Digest;

use crate::action::{Action, AttemptError, Workbench};

// Takes the nonce a proven statement came with, before anything is done on its word, so the statement serves once.
pub struct SpendGoogleNonce {
    workbench: Workbench,
}

impl SpendGoogleNonce {
    pub fn new(workbench: Workbench) -> Self {
        Self { workbench }
    }
}

impl Action for SpendGoogleNonce {
    type Input = Digest;
    // Whether it was ours, unspent and in time.
    type Outcome = bool;

    async fn attempt(&self, nonce: &Digest) -> Result<bool, AttemptError> {
        let database = &self.workbench.database;
        let Some(nonce) = database.challenges().find(nonce, Signer::Google).await? else {
            return Ok(false);
        };

        let now = self.workbench.clock.now();
        let is_live = nonce.is_live(now);
        let mut batch = Batch::new();
        batch.spend_challenge(nonce);
        database.commit(&batch, now).await?;

        Ok(is_live)
    }
}

use domain::batch::Batch;
use domain::challenge::{Challenge, Signer};
use domain::clock::EpochMillis;
use domain::secrets::Token;

use crate::action::{Action, AttemptError, Workbench};

pub struct MintedChallenge {
    pub challenge: Token,
    pub expires_at: EpochMillis,
}

pub struct MintChallenge {
    workbench: Workbench,
}

impl MintChallenge {
    pub fn new(workbench: Workbench) -> Self {
        Self { workbench }
    }
}

impl Action for MintChallenge {
    type Input = Signer;
    type Outcome = MintedChallenge;

    async fn attempt(&self, signer: &Signer) -> Result<MintedChallenge, AttemptError> {
        let now = self.workbench.clock.now();
        let minted = self.workbench.mint.token();
        let challenge = Challenge::new(minted.digest(), *signer, now);
        let expires_at = challenge.expires_at();

        let mut batch = Batch::new();
        batch.save_challenge(challenge);
        self.workbench.database.commit(&batch, now).await?;

        Ok(MintedChallenge {
            challenge: minted,
            expires_at,
        })
    }
}

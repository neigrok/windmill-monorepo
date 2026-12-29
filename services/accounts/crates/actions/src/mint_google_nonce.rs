use domain::batch::Batch;
use domain::clock::EpochMillis;
use domain::google_nonce::GoogleNonce;
use domain::secrets::Token;

use crate::action::{Action, AttemptError, Workbench};

pub struct MintedNonce {
    pub nonce: Token,
    pub expires_at: EpochMillis,
}

pub struct MintGoogleNonce {
    workbench: Workbench,
}

impl MintGoogleNonce {
    pub fn new(workbench: Workbench) -> Self {
        Self { workbench }
    }
}

impl Action for MintGoogleNonce {
    type Input = ();
    type Outcome = MintedNonce;

    async fn attempt(&self, _: &()) -> Result<MintedNonce, AttemptError> {
        let now = self.workbench.clock.now();
        let minted = self.workbench.mint.token();
        let nonce = GoogleNonce::new(minted.digest(), now);
        let expires_at = nonce.expires_at();

        let mut batch = Batch::new();
        batch.save_nonce(nonce);
        self.workbench.database.commit(&batch, now).await?;

        Ok(MintedNonce {
            nonce: minted,
            expires_at,
        })
    }
}

use domain::agent_key::{AgentKey, AgentKeyId, KeyName};
use domain::batch::Batch;
use domain::secrets::{Digest, Token};

use crate::action::{Action, AttemptError, Workbench};

pub struct KeyMinting {
    pub session: Digest,
    pub name: KeyName,
}

// The one time a key's secret is there to be shown.
pub struct MintedKey {
    pub key: AgentKey,
    pub token: Token,
}

pub struct MintAgentKey {
    workbench: Workbench,
}

impl MintAgentKey {
    pub fn new(workbench: Workbench) -> Self {
        Self { workbench }
    }
}

impl Action for MintAgentKey {
    type Input = KeyMinting;
    // None where the session is over by now.
    type Outcome = Option<MintedKey>;

    async fn attempt(&self, minting: &KeyMinting) -> Result<Option<MintedKey>, AttemptError> {
        let now = self.workbench.clock.now();
        let Some(signed_in) = self.workbench.find_signed_in(&minting.session, now).await? else {
            return Ok(None);
        };

        let token = self.workbench.mint.token();
        let key = AgentKey::new(
            AgentKeyId::new(self.workbench.mint.id()),
            token.digest(),
            signed_in.account().id(),
            minting.name.clone(),
            now,
        );

        // The account is saved as it was, so a close at the same moment ends this key too.
        let mut batch = Batch::new();
        batch.save_account(signed_in.account().clone());
        batch.save_key(key.clone());
        self.workbench.database.commit(&batch, now).await?;

        Ok(Some(MintedKey { key, token }))
    }
}

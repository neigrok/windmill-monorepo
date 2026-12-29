use domain::account::AccountId;
use domain::agent_key::AgentKeyId;
use domain::batch::Batch;

use crate::action::{Action, AttemptError, Workbench};

pub struct KeyEnding {
    pub account: AccountId,
    pub key: AgentKeyId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyEndingOutcome {
    Ended,
    NoneOfTheirs,
}

pub struct EndAgentKey {
    workbench: Workbench,
}

impl EndAgentKey {
    pub fn new(workbench: Workbench) -> Self {
        Self { workbench }
    }
}

impl Action for EndAgentKey {
    type Input = KeyEnding;
    type Outcome = KeyEndingOutcome;

    async fn attempt(&self, ending: &KeyEnding) -> Result<KeyEndingOutcome, AttemptError> {
        let database = &self.workbench.database;
        let key = database.agent_keys().find(ending.key).await?;
        let Some(key) = key.filter(|key| key.account() == ending.account) else {
            return Ok(KeyEndingOutcome::NoneOfTheirs);
        };

        let mut batch = Batch::new();
        batch.end_key(key);
        database.commit(&batch, self.workbench.clock.now()).await?;

        Ok(KeyEndingOutcome::Ended)
    }
}

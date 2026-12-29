use domain::account::AccountId;
use domain::agent_key::AgentKey;

use crate::action::{Action, AttemptError, Workbench};

pub struct ListAgentKeys {
    workbench: Workbench,
}

impl ListAgentKeys {
    pub fn new(workbench: Workbench) -> Self {
        Self { workbench }
    }
}

impl Action for ListAgentKeys {
    type Input = AccountId;
    type Outcome = Vec<AgentKey>;

    async fn attempt(&self, account: &AccountId) -> Result<Vec<AgentKey>, AttemptError> {
        Ok(self.workbench.database.agent_keys().find_by_account(*account).await?)
    }
}

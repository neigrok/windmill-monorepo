use domain::agent_client::{AgentClient, ClientId};

use crate::action::{Action, AttemptError, Workbench};

pub struct ReadClient {
    workbench: Workbench,
}

impl ReadClient {
    pub fn new(workbench: Workbench) -> Self {
        Self { workbench }
    }
}

impl Action for ReadClient {
    type Input = ClientId;
    type Outcome = Option<AgentClient>;

    async fn attempt(&self, client: &ClientId) -> Result<Option<AgentClient>, AttemptError> {
        Ok(self.workbench.database.agent_clients().find(client).await?)
    }
}

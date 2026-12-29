use std::sync::Arc;

use domain::account::AccountId;
use domain::agent_client::ClientId;
use domain::connection::ConnectedAgent;
use domain::tool_scope::McpResource;

use crate::action::{Action, AttemptError, Workbench};

pub struct ListConnections {
    workbench: Workbench,
    mcp: Arc<McpResource>,
}

impl ListConnections {
    pub fn new(workbench: Workbench, mcp: Arc<McpResource>) -> Self {
        Self { workbench, mcp }
    }
}

impl Action for ListConnections {
    type Input = AccountId;
    type Outcome = Vec<ConnectedAgent>;

    async fn attempt(&self, account: &AccountId) -> Result<Vec<ConnectedAgent>, AttemptError> {
        let database = &self.workbench.database;
        let connections = database.connections().find_by_account(*account).await?;
        let pairs = database.token_pairs().find_unspent(*account).await?;
        let ids: Vec<ClientId> = connections.iter().map(|agent| agent.client().clone()).collect();
        let clients = database.agent_clients().find_all(&ids).await?;

        let agents = connections.into_iter().map(|connection| {
            let client = clients.iter().find(|client| client.id() == connection.client());
            let name = client.map(|client| client.name().clone()).unwrap_or_default();
            ConnectedAgent::new(connection, name, &pairs, &self.mcp)
        });
        Ok(agents.collect())
    }
}

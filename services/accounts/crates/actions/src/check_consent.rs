use std::sync::Arc;

use domain::agent_client::ClientId;
use domain::consent::{ConsentRefused, ConsentRequest, ConsentTerms};
use domain::tool_scope::McpResource;

use crate::action::{Action, AttemptError, Workbench};

// Whether what an agent asks for may be put to its person at all.
pub struct CheckConsent {
    workbench: Workbench,
    mcp: Arc<McpResource>,
}

impl CheckConsent {
    pub fn new(workbench: Workbench, mcp: Arc<McpResource>) -> Self {
        Self { workbench, mcp }
    }
}

impl Action for CheckConsent {
    type Input = ConsentRequest;
    type Outcome = Result<ConsentTerms, ConsentRefused>;

    async fn attempt(
        &self,
        request: &ConsentRequest,
    ) -> Result<Result<ConsentTerms, ConsentRefused>, AttemptError> {
        let client = match ClientId::parse(&request.client) {
            Some(client) => self.workbench.database.agent_clients().find(&client).await?,
            None => None,
        };

        Ok(request.terms(client.as_ref(), &self.mcp))
    }
}

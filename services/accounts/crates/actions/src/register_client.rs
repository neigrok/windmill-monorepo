use domain::agent_client::{AgentClient, ClientId, ClientName};
use domain::batch::Batch;

use crate::action::{Action, AttemptError, Workbench};

pub struct ClientRegistration {
    pub redirects: Vec<String>,
    pub name: ClientName,
}

#[derive(Debug)]
pub enum RegistrationOutcome {
    Registered(AgentClient),
    BadRedirect,
    // The door is shut until the last hour's burst ages out.
    Crowded { unapproved: i64 },
}

pub struct RegisterClient {
    workbench: Workbench,
}

impl RegisterClient {
    pub fn new(workbench: Workbench) -> Self {
        Self { workbench }
    }
}

impl Action for RegisterClient {
    type Input = ClientRegistration;
    type Outcome = RegistrationOutcome;

    async fn attempt(
        &self,
        registration: &ClientRegistration,
    ) -> Result<RegistrationOutcome, AttemptError> {
        let database = &self.workbench.database;
        let now = self.workbench.clock.now();
        let id = ClientId::new(&self.workbench.mint.token());
        let client = AgentClient::new(id, &registration.redirects, registration.name.clone());
        let Some(client) = client else {
            return Ok(RegistrationOutcome::BadRedirect);
        };

        let since = now.before(AgentClient::UNAPPROVED_WINDOW);
        let unapproved = database.agent_clients().count_unapproved(since).await?;
        if unapproved >= AgentClient::MOST_UNAPPROVED {
            return Ok(RegistrationOutcome::Crowded { unapproved });
        }

        let mut batch = Batch::new();
        batch.save_client(client.clone());
        database.commit(&batch, now).await?;

        Ok(RegistrationOutcome::Registered(client))
    }
}

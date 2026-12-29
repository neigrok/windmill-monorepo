use domain::account::AccountId;
use domain::agent_client::ClientId;
use domain::batch::Batch;

use crate::action::{Action, AttemptError, Workbench};

pub struct ConnectionEnding {
    pub account: AccountId,
    pub client: ClientId,
}

// Codes the agent has yet to bring go too, or it would let itself in again. One that has nothing left is as good as ended.
pub struct EndConnection {
    workbench: Workbench,
}

impl EndConnection {
    pub fn new(workbench: Workbench) -> Self {
        Self { workbench }
    }
}

impl Action for EndConnection {
    type Input = ConnectionEnding;
    type Outcome = ();

    async fn attempt(&self, ending: &ConnectionEnding) -> Result<(), AttemptError> {
        let database = &self.workbench.database;
        let connection = database.connections().find(ending.account, &ending.client).await?;
        let consents = database.consents().find_by_client(ending.account, &ending.client).await?;

        let mut batch = Batch::new();
        for consent in consents {
            batch.spend_consent(consent);
        }
        if let Some(connection) = connection.filter(|connection| !connection.is_ended()) {
            batch.end_connection(connection);
        }
        database.commit(&batch, self.workbench.clock.now()).await?;

        Ok(())
    }
}

use domain::account::{AccountId, Close};
use domain::batch::Batch;

use crate::action::{Action, AttemptError, Workbench};

// Closes an account and ends whatever opens it. A sign-in brings the account back until the close is final, and none of those.
pub struct CloseAccount {
    workbench: Workbench,
}

impl CloseAccount {
    pub fn new(workbench: Workbench) -> Self {
        Self { workbench }
    }
}

impl Action for CloseAccount {
    type Input = AccountId;
    // None where the account is gone.
    type Outcome = Option<Close>;

    // The account is loaded first and saved, so whatever is made for it meanwhile makes the close begin again.
    async fn attempt(&self, id: &AccountId) -> Result<Option<Close>, AttemptError> {
        let database = &self.workbench.database;
        let Some(account) = database.accounts().find(*id).await? else {
            return Ok(None);
        };
        let sessions = database.sessions().find_by_account(*id).await?;
        let keys = database.agent_keys().find_by_account(*id).await?;
        let consents = database.consents().find_by_account(*id).await?;
        let connections = database.connections().find_by_account(*id).await?;

        let now = self.workbench.clock.now();
        let closed = account.closed(now);
        let close = closed.close();

        let mut batch = Batch::new();
        batch.save_account(closed);
        for session in sessions {
            batch.end_session(session);
        }
        for key in keys {
            batch.end_key(key);
        }
        for consent in consents {
            batch.spend_consent(consent);
        }
        for connection in connections {
            batch.end_connection(connection);
        }
        database.commit(&batch, now).await?;

        Ok(close)
    }
}

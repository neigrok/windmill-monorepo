use domain::account::{AccountId, Close};
use domain::batch::Batch;
use domain::caller::Caller;

use crate::action::{Action, AttemptError, Workbench};

pub struct AccountClosing {
    pub account: AccountId,
    pub caller: Caller,
}

// Closing also where it was closed before, so a repeat is answered as the first was, whose session the close ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClosingOutcome {
    Closing(Close),
    NobodySignedIn,
    SomeoneElses,
}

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
    type Input = AccountClosing;
    type Outcome = ClosingOutcome;

    // The account is loaded first and saved, so whatever is made for it meanwhile makes the close begin again.
    async fn attempt(&self, closing: &AccountClosing) -> Result<ClosingOutcome, AttemptError> {
        let id = closing.account;
        let signed_in = closing.caller.signed_in();
        if signed_in.is_some_and(|signed_in| signed_in.account().id() != id) {
            return Ok(ClosingOutcome::SomeoneElses);
        }

        let database = &self.workbench.database;
        let Some(account) = database.accounts().find(id).await? else {
            return Ok(ClosingOutcome::NobodySignedIn);
        };
        if let Some(close) = account.close() {
            return Ok(ClosingOutcome::Closing(close));
        }
        if signed_in.is_none() {
            return Ok(ClosingOutcome::NobodySignedIn);
        }

        let sessions = database.sessions().find_by_account(id).await?;
        let keys = database.agent_keys().find_by_account(id).await?;
        let consents = database.consents().find_by_account(id).await?;
        let connections = database.connections().find_by_account(id).await?;

        let now = self.workbench.clock.now();
        let close = Close::new(now);

        let mut batch = Batch::new();
        batch.save_account(account.closed(close));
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

        Ok(ClosingOutcome::Closing(close))
    }
}

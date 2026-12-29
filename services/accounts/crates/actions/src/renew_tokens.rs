use std::sync::Arc;

use domain::batch::Batch;
use domain::connection::{IssuedTokens, RefreshUse, TokenPair};
use domain::secrets::Digest;
use domain::tool_scope::McpResource;

use crate::action::{Action, AttemptError, Workbench};

pub struct TokenRenewal {
    pub refresh: Digest,
    pub client: String,
}

// A refresh token is spent for the next pair. One its own client brings again long after was copied, and ends the connection.
pub struct RenewTokens {
    workbench: Workbench,
    mcp: Arc<McpResource>,
}

impl RenewTokens {
    pub fn new(workbench: Workbench, mcp: Arc<McpResource>) -> Self {
        Self { workbench, mcp }
    }
}

impl Action for RenewTokens {
    type Input = TokenRenewal;
    // None where the token opens nothing, which its bringer is told no more about.
    type Outcome = Option<IssuedTokens>;

    async fn attempt(&self, renewal: &TokenRenewal) -> Result<Option<IssuedTokens>, AttemptError> {
        let database = &self.workbench.database;
        let now = self.workbench.clock.now();
        let pair = database.token_pairs().find_by_refresh(&renewal.refresh).await?;
        let Some(pair) = pair.filter(|pair| pair.client().as_str() == renewal.client) else {
            return Ok(None);
        };

        let account = database.accounts().find(pair.account()).await?;
        let is_open = account.is_some_and(|account| account.close().is_none());
        let connection = database.connections().find(pair.account(), pair.client()).await?;
        let Some(connection) = connection.filter(|connection| is_open && !connection.is_ended())
        else {
            return Ok(None);
        };
        let Some(scope) = pair.renewed_scope(&connection, &self.mcp) else {
            return Ok(None);
        };

        let mut batch = Batch::new();
        match pair.refresh_use(now) {
            RefreshUse::Expired | RefreshUse::Retried => return Ok(None),
            RefreshUse::Replayed => {
                let consents = database.consents();
                for consent in consents.find_by_client(pair.account(), pair.client()).await? {
                    batch.spend_consent(consent);
                }
                batch.end_connection(connection);
                database.commit(&batch, now).await?;
                return Ok(None);
            }
            RefreshUse::Live => {}
        }

        let issued = IssuedTokens {
            access: self.workbench.mint.token(),
            refresh: self.workbench.mint.token(),
            scope,
        };
        let renewed = TokenPair::new(&issued, &connection, pair.resource(), now);

        // The connection is saved as it was, so an end at the same moment takes the new pair too.
        batch.save_connection(connection);
        batch.save_tokens(pair.spent(now));
        batch.save_tokens(renewed);
        database.commit(&batch, now).await?;

        Ok(Some(issued))
    }
}

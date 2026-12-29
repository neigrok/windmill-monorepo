use domain::agent_client::AgentClient;
use domain::apple_revoke::AppleRevoke;
use domain::connection::TokenPair;
use domain::retention::RetentionWindows;
use storage::errors::StoreFault;

use crate::action::Workbench;

// How many rows went, by what they were.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct DroppedRows {
    pub mails: u64,
    pub apple_tickets: u64,
    pub apple_walks: u64,
    pub google_nonces: u64,
    pub network_counts: u64,
    pub consents: u64,
    pub token_pairs: u64,
    pub clients: u64,
    pub apple_revokes: u64,
    pub events: u64,
    pub feedback: u64,
    pub server_errors: u64,
}

// Drops the rows that are good for nothing any more, some of each at a time. No row of these is ever used again, so nothing races.
pub struct DropExpired {
    workbench: Workbench,
    windows: RetentionWindows,
}

impl DropExpired {
    const MOST_OF_EACH: i64 = 5_000;

    pub fn new(workbench: Workbench, windows: RetentionWindows) -> Self {
        Self { workbench, windows }
    }

    pub async fn drop_rows(&self) -> Result<DroppedRows, StoreFault> {
        let database = &self.workbench.database;
        let now = self.workbench.clock.now();
        let most = Self::MOST_OF_EACH;

        let mut dropped = DroppedRows {
            mails: database.sign_in_mails().drop_expired(now, most).await?,
            apple_tickets: database.apple_tickets().drop_expired(now, most).await?,
            apple_walks: database.apple_walks().drop_expired(now, most).await?,
            google_nonces: database.google_nonces().drop_expired(now, most).await?,
            network_counts: database.network_counts().drop_expired(now, most).await?,
            consents: database.consents().drop_expired(now, most).await?,
            ..DroppedRows::default()
        };

        let spent_before = now.before(TokenPair::SPENT_KEPT);
        let registered_before = now.before(AgentClient::UNAPPROVED_KEPT);
        let owed_before = now.before(AppleRevoke::GIVEN_UP_AFTER);
        dropped.token_pairs = database.token_pairs().drop_expired(now, spent_before, most).await?;
        dropped.clients = database.agent_clients().drop_unapproved(registered_before, most).await?;
        dropped.apple_revokes = database.apple_revokes().drop_older(owed_before, most).await?;

        if let Some(window) = self.windows.events {
            dropped.events = database.events().drop_older(now.before(window), most).await?;
        }
        if let Some(window) = self.windows.feedback {
            dropped.feedback = database.feedback().drop_older(now.before(window), most).await?;
        }
        if let Some(window) = self.windows.server_errors {
            let errors = database.server_errors();
            dropped.server_errors = errors.drop_older(now.before(window), most).await?;
        }
        Ok(dropped)
    }
}

use std::sync::Arc;

use domain::batch::Batch;
use domain::caller::SignedIn;
use domain::clock::EpochMillis;
use domain::credential::{AgentAccess, Audience, Credential};
use domain::secrets::Digest;
use domain::session::UserAgent;
use domain::tool_scope::McpResource;

use crate::action::{Action, AttemptError, Workbench};

pub struct SentToken {
    pub token: Digest,
    pub audience: Audience,
}

// Whose a token is and what it opens, for the product service it was sent to. The use is noted, once a minute at most.
pub struct ResolveCredential {
    workbench: Workbench,
    mcp: Arc<McpResource>,
}

impl ResolveCredential {
    pub fn new(workbench: Workbench, mcp: Arc<McpResource>) -> Self {
        Self { workbench, mcp }
    }

    async fn resolve_session(
        &self,
        signed_in: SignedIn,
        now: EpochMillis,
    ) -> Result<Credential, AttemptError> {
        let unnamed = UserAgent::new(String::new());
        let Some(session) = signed_in.session().used(&unnamed, now) else {
            return Ok(Credential::Session(Box::new(signed_in)));
        };

        let mut batch = Batch::new();
        batch.save_session(session.clone());
        self.workbench.database.commit(&batch, now).await?;
        Ok(Credential::Session(Box::new(
            signed_in.with_session(session),
        )))
    }

    async fn resolve_key(
        &self,
        token: &Digest,
        now: EpochMillis,
    ) -> Result<Option<Credential>, AttemptError> {
        let database = &self.workbench.database;
        let key = database.agent_keys().find_by_digest(token).await?;
        let Some(key) = key.filter(|key| key.is_live(now)) else {
            return Ok(None);
        };
        let account = database.accounts().find(key.account()).await?;
        if account.is_none_or(|account| account.close().is_some()) {
            return Ok(None);
        }

        if let Some(used) = key.used(now) {
            let mut batch = Batch::new();
            batch.save_key(used);
            database.commit(&batch, now).await?;
        }
        Ok(Some(Credential::Key(key)))
    }

    async fn resolve_access(
        &self,
        token: &Digest,
        now: EpochMillis,
    ) -> Result<Option<Credential>, AttemptError> {
        let database = &self.workbench.database;
        let Some(pair) = database.token_pairs().find_by_access(token).await? else {
            return Ok(None);
        };
        let connection = database.connections().find(pair.account(), pair.client()).await?;
        let Some(connection) = connection else {
            return Ok(None);
        };
        let account = database.accounts().find(pair.account()).await?;
        if account.is_none_or(|account| account.close().is_some()) {
            return Ok(None);
        }

        let client = database.agent_clients().find(pair.client()).await?;
        let access = AgentAccess::new(&pair, &connection, client.as_ref(), &self.mcp, now);
        let Some(access) = access else {
            return Ok(None);
        };

        if let Some(used) = connection.used(now) {
            let mut batch = Batch::new();
            batch.save_connection(used);
            database.commit(&batch, now).await?;
        }
        Ok(Some(Credential::Access(access)))
    }
}

impl Action for ResolveCredential {
    type Input = SentToken;
    type Outcome = Option<Credential>;

    async fn attempt(&self, sent: &SentToken) -> Result<Option<Credential>, AttemptError> {
        let now = self.workbench.clock.now();
        let session = self.workbench.find_signed_in(&sent.token, now).await?;

        match (session, sent.audience) {
            (Some(signed_in), Audience::App) => {
                self.resolve_session(signed_in, now).await.map(Some)
            }
            // An agent's use of a session is no use by the device it belongs to.
            (Some(signed_in), Audience::Mcp) => Ok(Some(Credential::Session(Box::new(signed_in)))),
            (None, Audience::App) => Ok(None),
            (None, Audience::Mcp) => match self.resolve_key(&sent.token, now).await? {
                Some(key) => Ok(Some(key)),
                None => self.resolve_access(&sent.token, now).await,
            },
        }
    }
}

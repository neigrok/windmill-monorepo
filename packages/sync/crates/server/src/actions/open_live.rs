use std::sync::Arc;

use sync_core::clock::EpochMs;
use sync_core::codes::ErrorCode;

use crate::client::{Client, ClientAddress};
use crate::envelope::{Answer, Received, SentCredentials};
use crate::errors::{ActionFault, LiveRefusal};
use crate::live::hub::LiveHub;
use crate::live::inbox::Inbox;
use crate::live::outbox::Outbox;
use crate::live::subscriber::Subscriber;
use crate::ports::principal::Credentials;
use crate::ports::store::{AccountState, ReadTransaction, Store};

// `GET /v1/sync/live`: registered before credentials and erasure are checked, so no revocation passes it by.
pub struct OpenLive<'a, S, C> {
    store: &'a S,
    credentials: &'a C,
    hub: &'a Arc<LiveHub>,
}

// A socket's inbox for what its client sends, subscriber for what it asks, outbox to send from; or a refusal.
pub enum Upgrade {
    Open(Inbox, Subscriber, Outbox),
    Refused(Answer),
}

impl<'a, S: Store, C: Credentials> OpenLive<'a, S, C> {
    pub fn new(store: &'a S, credentials: &'a C, hub: &'a Arc<LiveHub>) -> Self {
        Self {
            store,
            credentials,
            hub,
        }
    }

    // `address` is where the client is, which counts an anonymous one.
    pub async fn run(
        &self,
        received: &Received<'_>,
        address: ClientAddress,
        server_now: EpochMs,
    ) -> Result<Upgrade, ActionFault> {
        let envelope = received.envelope(self.store.registry(), self.credentials).await?;
        let principal = match envelope.principal() {
            Ok(principal) => principal,
            Err(code) => return self.refused(code, server_now).await,
        };

        let served = principal.account().cloned();
        let client = Client::new(&principal, address);
        let registered = match self.hub.register(principal, client) {
            Ok(registered) => registered,
            Err(refusal) => {
                match refusal {
                    LiveRefusal::Client { .. } => tracing::info!(%refusal, "an upgrade is refused"),
                    LiveRefusal::Process { .. } | LiveRefusal::Anonymous { .. } => {
                        tracing::warn!(%refusal, "an upgrade is refused");
                    }
                }
                let epoch = self.store.read().await?.find_epoch().await?;
                let answer =
                    Answer::error(ErrorCode::Unavailable, served.as_ref(), &epoch, server_now);
                return Ok(Upgrade::Refused(answer));
            }
        };

        let sent = SentCredentials::new(received.headers());
        let Some((inbox, subscriber, outbox)) = registered.prove(&sent, self.credentials).await?
        else {
            return self.refused(ErrorCode::Unauthenticated, server_now).await;
        };

        let Some(account) = served else {
            return Ok(Upgrade::Open(inbox, subscriber, outbox));
        };
        let state = self.store.read().await?.find_account_state(&account).await?;
        match state {
            AccountState::Open => Ok(Upgrade::Open(inbox, subscriber, outbox)),
            AccountState::Fenced | AccountState::Erased => {
                tracing::info!(
                    state = state.name(),
                    "an upgrade is refused: its account is closed"
                );
                self.refused(ErrorCode::Unauthenticated, server_now).await
            }
        }
    }

    async fn refused(&self, code: ErrorCode, server_now: EpochMs) -> Result<Upgrade, ActionFault> {
        let epoch = self.store.read().await?.find_epoch().await?;
        Ok(Upgrade::Refused(Answer::refused(code, &epoch, server_now)))
    }
}

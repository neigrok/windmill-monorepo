use std::sync::Arc;

use sync_core::clock::EpochMs;

use crate::client::{Client, ClientAddress};
use crate::envelope::{Answer, ErrorCode, Received, SentCredentials};
use crate::errors::{ActionFault, LiveRefusal};
use crate::live::hub::LiveHub;
use crate::live::inbox::Inbox;
use crate::live::outbox::Outbox;
use crate::live::subscriber::Subscriber;
use crate::ports::principal::Credentials;
use crate::ports::store::{ReadTransaction, Store};

// `GET /v1/sync/live`: a live socket for whoever its upgrade is served as, counted as its client's and
// registered before its credentials are proven for good and its account is found not erased, so no
// revocation and no erasure passes it by.
pub struct OpenLive<'a, S, C> {
    store: &'a S,
    credentials: &'a C,
    hub: &'a Arc<LiveHub>,
}

// What an upgrade becomes: the parts of its socket, one to hand what the client sends, one that carries out
// what it asks and one to send from, or the answer it gets instead.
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
        if self.store.read().await?.is_erased(&account).await? {
            tracing::info!("an upgrade is refused: its account is erased");
            return self.refused(ErrorCode::Unauthenticated, server_now).await;
        }
        Ok(Upgrade::Open(inbox, subscriber, outbox))
    }

    async fn refused(&self, code: ErrorCode, server_now: EpochMs) -> Result<Upgrade, ActionFault> {
        let epoch = self.store.read().await?.find_epoch().await?;
        Ok(Upgrade::Refused(Answer::refused(code, &epoch, server_now)))
    }
}

use std::collections::BTreeMap;

use sync_core::clock::EpochMs;
use sync_core::codes::ErrorCode;
use sync_core::id::{ScopeKey, ScopePlace};

use crate::envelope::{Answer, Received};
use crate::errors::ActionFault;
use crate::hello::{HelloAnswer, Holding};
use crate::ports::principal::Credentials;
use crate::ports::store::{AccountState, ReadTransaction, Store};

// `GET /v1/sync/hello`: the versions served and an open account's product scopes, in one snapshot after its credential.
pub struct Hello<'a, S, C> {
    store: &'a S,
    credentials: &'a C,
}

impl<'a, S: Store, C: Credentials> Hello<'a, S, C> {
    pub fn new(store: &'a S, credentials: &'a C) -> Self {
        Self { store, credentials }
    }

    pub async fn run(
        &self,
        received: &Received<'_>,
        server_now: EpochMs,
    ) -> Result<Answer, ActionFault> {
        let registry = self.store.registry();
        let envelope = received.envelope(registry, self.credentials).await?;
        let mut snapshot = self.store.read().await?;
        let epoch = snapshot.find_epoch().await?;

        let principal = match envelope.principal() {
            Ok(principal) => principal,
            Err(code) => return Ok(Answer::refused(code, &epoch, server_now)),
        };
        let Some(account) = principal.account() else {
            let anonymous = HelloAnswer::anonymous(registry, &epoch, server_now);
            return Ok(Answer::ok(anonymous.into_canonical()));
        };
        let state = snapshot.find_account_state(account).await?;
        match state {
            AccountState::Open => {}
            AccountState::Fenced | AccountState::Erased => {
                tracing::info!(
                    state = state.name(),
                    "a hello is refused: its account is closed"
                );
                return Ok(Answer::refused(
                    ErrorCode::Unauthenticated,
                    &epoch,
                    server_now,
                ));
            }
        }

        let mut holdings = BTreeMap::new();
        for product in registry.products() {
            let scope = ScopeKey::named(&ScopePlace::Product {
                account: account.clone(),
                product: product.name().clone(),
            });

            let tally = match registry.headline_type(product.id()) {
                Some(headline) => Some(snapshot.tally_visible(&scope, headline).await?),
                None => None,
            };
            let primary_types = registry.primary_types(product.id());
            let holds_records = snapshot.holds_visible(&scope, &primary_types).await?;

            holdings.insert(product.id(), Holding::new(holds_records, tally));
        }

        let served = HelloAnswer::new(registry, &epoch, server_now, account, &holdings);
        Ok(Answer::ok(served.into_canonical()))
    }
}

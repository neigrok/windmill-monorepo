use std::collections::BTreeSet;

use sync_core::id::AccountId;

use crate::engine::Engine;
use crate::errors::{OpenError, Panic, StoreFault};
use crate::fence::Footprint;
use crate::ports::store::{
    AccountRepository, AccountState, ReplicaRepository, RequestRepository, ScopeRepository, Store,
    WriteTransaction,
};

impl<S: Store, R, C, I, E, P, Rt> Engine<S, R, C, I, E, P, Rt> {
    // What the account holds and, where it holds nothing, its fence, in one write under its turn: no push lands between.
    pub async fn fence_account(&self, account: &AccountId) -> Result<Footprint, StoreFault> {
        let owners = BTreeSet::from([account.clone()]);
        let held = self.gates().hold(&owners).await?;

        let fenced = Panic::catch(async {
            let (mut transaction, state) = match self.write(account).await {
                Ok(transaction) => (transaction, AccountState::Open),
                Err(OpenError::Fenced) => (self.store().maintain().await?, AccountState::Fenced),
                Err(OpenError::Erased) => (self.store().maintain().await?, AccountState::Erased),
                Err(OpenError::Store(fault)) => return Err(fault),
            };

            let found = async {
                transaction.accounts().lock(account).await?;
                let holds_scopes = transaction.scopes().holds_owned(account).await?;
                let holds_replicas = transaction.replicas().holds_owned(account).await?;
                let holds_requests = transaction.requests().holds_owned(account).await?;
                Ok(Footprint::new(holds_scopes, holds_replicas, holds_requests))
            };
            let footprint = match found.await {
                Ok(footprint) => footprint,
                Err(fault) => {
                    if let Err(rollback) = transaction.rollback().await {
                        tracing::warn!(%rollback, "a fence's failed read's rollback failed too");
                    }
                    return Err(fault);
                }
            };

            transaction.commit(footprint.fence(account, state)).await?;
            Ok((footprint, state))
        });
        let fenced = fenced.await;
        drop(held);

        let (footprint, state) = fenced?;
        tracing::info!(
            state = state.name(),
            holds = footprint.holds(),
            "an account's footprint is asked under its fence"
        );
        Ok(footprint)
    }
}

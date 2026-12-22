use std::collections::BTreeSet;

use sync_core::id::AccountId;
use sync_core::seq::FenceOrder;

use crate::engine::Engine;
use crate::errors::{FenceError, OpenError, Panic, StoreFault};
use crate::fence::FenceAsk;
use crate::ports::store::{
    AccountRepository, Batch, FenceRepository, Footprint, Store, WriteTransaction,
};

impl<S: Store, R, C, I, E, P, Rt> Engine<S, R, C, I, E, P, Rt> {
    // What the account holds and its fence at `order`, decided in the one write that holds its key: no push lands between.
    pub async fn fence_account(
        &self,
        account: &AccountId,
        order: FenceOrder,
    ) -> Result<Footprint, FenceError> {
        let owners = BTreeSet::from([account.clone()]);
        let held = self.gates().hold(&owners).await?;
        let asked = FenceAsk::new(account.clone(), order);

        let fenced = Panic::catch(async {
            let mut transaction = match self.write(account).await {
                Ok(transaction) => transaction,
                Err(OpenError::Fenced | OpenError::Erased) => self.store().maintain().await?,
                Err(OpenError::Store(fault)) => return Err(FenceError::Store(fault)),
            };

            let found = async {
                transaction.accounts().lock(account).await?;
                let state = transaction.find_account_state(account).await?;
                let kept = transaction.fences().find(account).await?;
                let footprint = transaction.find_footprint(account).await?;
                Ok::<_, StoreFault>((state, kept, footprint))
            };
            let (state, kept, footprint) = match found.await {
                Ok(found) => found,
                Err(fault) => {
                    if let Err(rollback) = transaction.rollback().await {
                        tracing::warn!(%rollback, "a fence's failed read's rollback failed too");
                    }
                    return Err(FenceError::Store(fault));
                }
            };

            let raised = match asked.raise(kept.as_ref(), state, footprint) {
                Ok(raised) => raised,
                Err(refused) => {
                    transaction.rollback().await?;
                    return Err(refused);
                }
            };

            let mut batch = Batch::new();
            if let Some(fence) = raised {
                batch.put_fence(fence);
            }
            transaction.commit(batch).await?;
            Ok((state, footprint))
        });
        let fenced = fenced.await;
        drop(held);

        let (state, footprint) = fenced?;
        tracing::info!(
            state = state.name(),
            holds = footprint.holds(),
            order = order.get(),
            "an account's footprint is asked under its fence"
        );
        Ok(footprint)
    }
}

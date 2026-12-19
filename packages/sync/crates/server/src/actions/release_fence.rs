use std::collections::BTreeSet;

use sync_core::id::AccountId;

use crate::engine::Engine;
use crate::errors::{Panic, StoreFault};
use crate::ports::store::{AccountRepository, Batch, Store, WriteTransaction};

impl<S: Store, R, C, I, E, P, Rt> Engine<S, R, C, I, E, P, Rt> {
    // The account's writes open again, behind any fence that waited for its gate first; idempotent, an erasure stays.
    pub async fn release_fence(&self, account: &AccountId) -> Result<(), StoreFault> {
        let owners = BTreeSet::from([account.clone()]);
        let held = self.gates().hold(&owners).await?;

        let released = Panic::catch(async {
            let mut transaction = self.store().maintain().await?;
            let locked = transaction.accounts().lock(account).await;
            if let Err(fault) = locked {
                if let Err(rollback) = transaction.rollback().await {
                    tracing::warn!(%rollback, "a fence release's failed lock's rollback failed too");
                }
                return Err(fault);
            }

            let mut batch = Batch::new();
            batch.release_fence(account.clone());
            transaction.commit(batch).await
        });
        let released = released.await;
        drop(held);

        released?;
        tracing::info!("an account's fence is released");
        Ok(())
    }
}

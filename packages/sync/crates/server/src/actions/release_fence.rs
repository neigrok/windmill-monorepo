use std::collections::BTreeSet;

use sync_core::id::AccountId;
use sync_core::seq::FenceOrder;

use crate::engine::Engine;
use crate::errors::{Panic, StoreFault};
use crate::fence::{FenceAsk, Released};
use crate::ports::store::{AccountRepository, Batch, FenceRepository, Store, WriteTransaction};

impl<S: Store, R, C, I, E, P, Rt> Engine<S, R, C, I, E, P, Rt> {
    // Lifts a fence of `order` or an earlier one under the account's key and keeps `order`; idempotent, an erasure stays.
    pub async fn release_fence(
        &self,
        account: &AccountId,
        order: FenceOrder,
    ) -> Result<Released, StoreFault> {
        let owners = BTreeSet::from([account.clone()]);
        let held = self.gates().hold(&owners).await?;
        let asked = FenceAsk::new(account.clone(), order);

        let released = Panic::catch(async {
            let mut transaction = self.store().maintain().await?;

            let found = async {
                transaction.accounts().lock(account).await?;
                let state = transaction.find_account_state(account).await?;
                let kept = transaction.fences().find(account).await?;
                Ok::<_, StoreFault>((state, kept))
            };
            let (state, kept) = match found.await {
                Ok(found) => found,
                Err(fault) => {
                    if let Err(rollback) = transaction.rollback().await {
                        tracing::warn!(%rollback, "a fence release's failed read's rollback failed too");
                    }
                    return Err(fault);
                }
            };

            let released = asked.release(kept.as_ref(), state);
            let mut batch = Batch::new();
            match &released {
                Released::Lifted(fence) | Released::Recorded(fence) => {
                    batch.put_fence(fence.clone())
                }
                Released::Older { .. } | Released::Already { .. } | Released::Erased => {}
            }
            transaction.commit(batch).await?;
            Ok::<_, StoreFault>(released)
        });
        let released = released.await;
        drop(held);

        let released = released?;
        match &released {
            Released::Lifted(_) => {
                tracing::info!(order = order.get(), "an account's fence is released")
            }
            Released::Recorded(_) => tracing::info!(
                order = order.get(),
                "a release found no fence standing and keeps its order as the mark"
            ),
            Released::Older { standing } => tracing::warn!(
                sent = order.get(),
                standing = standing.get(),
                "a release older than the fence standing is ignored"
            ),
            Released::Already { kept } => tracing::info!(
                sent = order.get(),
                kept = kept.get(),
                "a release at or below the order kept is answered, nothing written"
            ),
            Released::Erased => tracing::info!(
                order = order.get(),
                "a release of an erased account is answered, nothing written"
            ),
        }
        Ok(released)
    }
}

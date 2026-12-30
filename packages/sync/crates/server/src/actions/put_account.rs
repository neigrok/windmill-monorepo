use std::slice;

use sync_core::id::{AccountId, AccountName};
use sync_core::seq::NameOrder;

use crate::engine::Engine;
use crate::errors::PutAccountError;
use crate::ports::store::{Account, AccountRepository, Batch, Store, WriteTransaction};

// What a put came to: its name kept, or one the platform sent later kept over it, and this one written nowhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Named {
    Kept,
    Superseded { kept: NameOrder },
}

impl<S: Store, R, C, I, E, P, Rt> Engine<S, R, C, I, E, P, Rt> {
    // The name a tree page shows its owner, kept unless the platform sent a later one first; an erased account is named no more.
    pub async fn put_account(
        &self,
        id: &AccountId,
        name: &str,
        order: NameOrder,
    ) -> Result<Named, PutAccountError> {
        let name = AccountName::new(name)?;

        let mut transaction = self.write(id).await?;
        let found = transaction.accounts().find(slice::from_ref(id)).await;
        let kept = match found {
            Ok(kept) => kept,
            Err(fault) => {
                if let Err(rollback) = transaction.rollback().await {
                    tracing::warn!(%rollback, "a put's failed read's rollback failed too");
                }
                return Err(PutAccountError::Store(fault));
            }
        };

        let named = Account::new(id.clone(), name, order);
        if let Some(kept) = kept.iter().find(|kept| named.is_older_than(kept)) {
            let kept = kept.name_order();
            transaction.rollback().await?;
            return Ok(Named::Superseded { kept });
        }

        let mut batch = Batch::new();
        batch.put_account(named);
        transaction.commit(batch).await?;

        Ok(Named::Kept)
    }
}

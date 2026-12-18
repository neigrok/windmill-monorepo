use sync_core::id::{AccountId, AccountName};

use crate::engine::Engine;
use crate::errors::PutAccountError;
use crate::ports::store::{Account, Batch, Store, WriteTransaction};

impl<S: Store, R, C, I, E, P, Rt> Engine<S, R, C, I, E, P, Rt> {
    // sync-server.md §9.4: the name a tree page's header shows of its owner, upserted at sign-up and at each
    // rename. A name no store keeps is refused before any statement, and an erased account is named no
    // more. A rename reaches no live socket: a page shows it the next time its tree is pulled.
    pub async fn put_account(&self, id: &AccountId, name: &str) -> Result<(), PutAccountError> {
        let name = AccountName::new(name)?;

        let epoch = self.epoch().await?;
        let transaction = self.store().write(id, epoch).await?;
        let mut batch = Batch::new();
        batch.put_account(Account::new(id.clone(), name));
        transaction.commit(batch).await?;

        Ok(())
    }
}

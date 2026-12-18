use sync_core::id::{AccountId, AccountName};

use crate::engine::Engine;
use crate::errors::PutAccountError;
use crate::ports::store::{Account, Batch, Store, WriteTransaction};

impl<S: Store, R, C, I, E, P, Rt> Engine<S, R, C, I, E, P, Rt> {
    // The owner name tree pages show; one no store keeps is refused up front, and an erased account is named no more.
    pub async fn put_account(&self, id: &AccountId, name: &str) -> Result<(), PutAccountError> {
        let name = AccountName::new(name)?;

        let transaction = self.write(id).await?;
        let mut batch = Batch::new();
        batch.put_account(Account::new(id.clone(), name));
        transaction.commit(batch).await?;

        Ok(())
    }
}

use std::sync::Arc;

use binding::stored_pages::StoredPages;
use echoes::batch::EchoBatch;
use echoes::echo_account::{EchoAccount, EchoesAnswer};
use echoes::ids::AccountId;
use echoes::ports::{BatchWriter, EchoAccountRepository};
use sync_server::errors::StoreFault;
use sync_server::ports::store::{ReadTransaction, Store};

use crate::errors::{ActionFailure, CommitFailure};
use crate::transactions::commit_batch;

// Keeps the person's answer about Echoes. One not later than the answer held changes nothing, so it may be told twice.
pub struct AnswerEchoes<S, T> {
    store: Arc<S>,
    tables: T,
}

impl<S, T> AnswerEchoes<S, T>
where
    S: Store,
    T: EchoAccountRepository<S::Read, Fault = StoreFault>
        + BatchWriter<S::ProductStorage, Fault = StoreFault>,
{
    pub const ATTEMPTS: usize = 3;

    pub fn new(store: Arc<S>, tables: T) -> AnswerEchoes<S, T> {
        AnswerEchoes { store, tables }
    }

    pub async fn run(
        &self,
        account: &AccountId,
        answer: EchoesAnswer,
    ) -> Result<(), ActionFailure> {
        for _ in 0..Self::ATTEMPTS {
            let mut read = self.store.read().await?;
            let epoch = read.find_epoch().await?;
            let held = self.tables.find_account(&mut read, account).await?;
            drop(read);

            let held = held.unwrap_or_else(|| EchoAccount::first(account.clone()));
            let Some(answered) = held.hear(answer) else {
                return Ok(());
            };
            let mut batch = EchoBatch::new();
            batch.save_account(answered);

            let write = self.store.write(&StoredPages::account(account)?, &epoch).await;
            match commit_batch(&self.tables, write, &batch).await {
                // An erased account has nothing left to answer for.
                Ok(()) | Err(CommitFailure::Erased) => return Ok(()),
                Err(CommitFailure::Moved(_)) => {}
                Err(CommitFailure::Fenced) => return Err(ActionFailure::Fenced),
                Err(CommitFailure::Store(fault)) => return Err(fault.into()),
            }
        }

        Err(ActionFailure::Contended {
            attempts: Self::ATTEMPTS,
        })
    }
}

use std::sync::Arc;

use binding::stored_pages::StoredPages;
use echoes::answers::Refusal;
use echoes::derivation::Claim;
use echoes::ports::{BatchWriter, EchoAccountRepository, EchoPageRepository};
use echoes::versions::PipelineVersions;
use product_journal::clock::EpochMillis;
use sync_server::errors::StoreFault;
use sync_server::ports::store::{ReadTransaction, Store};

use crate::errors::{ActionFailure, CommitFailure};
use crate::transactions::commit_batch;

// Stores what a refused call leaves of the page it was made for, and of its account.
pub struct RefuseCall<S, T> {
    store: Arc<S>,
    tables: T,
}

impl<S, T> RefuseCall<S, T>
where
    S: Store,
    T: EchoAccountRepository<S::Read, Fault = StoreFault>
        + EchoPageRepository<S::Read, Fault = StoreFault>
        + BatchWriter<S::ProductStorage, Fault = StoreFault>,
{
    pub const ATTEMPTS: usize = 3;

    pub fn new(store: Arc<S>, tables: T) -> RefuseCall<S, T> {
        RefuseCall { store, tables }
    }

    pub async fn run(
        &self,
        claim: &Claim,
        refusal: Refusal,
        versions: &PipelineVersions,
        now: EpochMillis,
    ) -> Result<(), ActionFailure> {
        let account = claim.account().account();
        for _ in 0..Self::ATTEMPTS {
            let mut read = self.store.read().await?;
            let epoch = read.find_epoch().await?;
            let held = self.tables.find_account(&mut read, account).await?;
            let page = self.tables.find_page(&mut read, account, claim.page().day()).await?;
            drop(read);
            let Some((held, page)) = held.zip(page) else {
                return Ok(());
            };

            let batch = claim.clone().reloaded(held, page).refuse(refusal, versions, now);

            let write = self.store.write(&StoredPages::account(account)?, &epoch).await;
            match commit_batch(&self.tables, write, &batch).await {
                Ok(()) | Err(CommitFailure::Fenced | CommitFailure::Erased) => return Ok(()),
                Err(CommitFailure::Moved(_)) => {}
                Err(CommitFailure::Store(fault)) => return Err(fault.into()),
            }
        }

        Err(ActionFailure::Contended {
            attempts: Self::ATTEMPTS,
        })
    }
}

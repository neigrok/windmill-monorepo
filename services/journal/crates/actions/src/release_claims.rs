use std::sync::Arc;

use binding::stored_pages::StoredPages;
use echoes::batch::EchoBatch;
use echoes::ports::{BatchWriter, EchoPageRepository};
use product_journal::clock::EpochMillis;
use sync_server::errors::StoreFault;
use sync_server::ports::store::{ReadTransaction, Store};

use crate::errors::{ActionFailure, CommitFailure};
use crate::transactions::commit_batch;

// Gives back every claim there is, each as a call without an answer. One worker makes them one after another, so a claim that stands before a pass was lost by one that was cut.
pub struct ReleaseClaims<S, T> {
    store: Arc<S>,
    tables: T,
}

impl<S, T> ReleaseClaims<S, T>
where
    S: Store,
    T: EchoPageRepository<S::Read, Fault = StoreFault>
        + BatchWriter<S::ProductStorage, Fault = StoreFault>,
{
    pub fn new(store: Arc<S>, tables: T) -> ReleaseClaims<S, T> {
        ReleaseClaims { store, tables }
    }

    pub async fn run(&self, now: EpochMillis) -> Result<(), ActionFailure> {
        let mut read = self.store.read().await?;
        let epoch = read.find_epoch().await?;
        let claimed = self.tables.find_claimed(&mut read).await?;
        drop(read);

        for page in claimed {
            let account = StoredPages::account(page.account())?;
            let mut batch = EchoBatch::new();
            batch.save_page(page.lose(now));

            let write = self.store.write(&account, &epoch).await;
            match commit_batch(&self.tables, write, &batch).await {
                // A page saved since is claimed no more, and one of an erased account is nobody's to give back.
                Ok(())
                | Err(CommitFailure::Moved(_) | CommitFailure::Fenced | CommitFailure::Erased) => {}
                Err(CommitFailure::Store(fault)) => return Err(fault.into()),
            }
        }

        Ok(())
    }
}

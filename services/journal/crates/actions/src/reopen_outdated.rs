use std::sync::Arc;

use binding::stored_pages::StoredPages;
use echoes::batch::{EchoBatch, Sweep};
use echoes::ports::{BatchWriter, EchoPageRepository};
use echoes::versions::PipelineVersions;
use product_journal::clock::EpochMillis;
use sync_server::errors::StoreFault;
use sync_server::ports::store::{ReadTransaction, Store};

use crate::errors::{ActionFailure, CommitFailure};
use crate::transactions::commit_batch;

// Has every page that ended under other versions looked at again, for the accounts that wrote in the last day.
pub struct ReopenOutdated<S, T> {
    store: Arc<S>,
    tables: T,
}

impl<S, T> ReopenOutdated<S, T>
where
    S: Store,
    T: EchoPageRepository<S::Read, Fault = StoreFault>
        + BatchWriter<S::ProductStorage, Fault = StoreFault>,
{
    pub const ACCOUNTS: usize = 20;

    pub fn new(store: Arc<S>, tables: T) -> ReopenOutdated<S, T> {
        ReopenOutdated { store, tables }
    }

    // How many accounts it did so for, of the few it takes at a time.
    pub async fn run(
        &self,
        served: &PipelineVersions,
        now: EpochMillis,
    ) -> Result<usize, ActionFailure> {
        let day_ago = EpochMillis::new(now.millis().saturating_sub(EpochMillis::DAY_MILLIS));
        let mut read = self.store.read().await?;
        let epoch = read.find_epoch().await?;
        let accounts =
            self.tables.find_outdated_accounts(&mut read, served, day_ago, Self::ACCOUNTS).await?;
        drop(read);

        let mut reopened = 0;
        for account in accounts {
            let mut batch = EchoBatch::new();
            let served = served.clone();
            batch.sweep(&account, Sweep::Outdated { served, now });

            let write = self.store.write(&StoredPages::account(&account)?, &epoch).await;
            match commit_batch(&self.tables, write, &batch).await {
                Ok(()) => reopened += 1,
                Err(CommitFailure::Moved(_) | CommitFailure::Fenced | CommitFailure::Erased) => {}
                Err(CommitFailure::Store(fault)) => return Err(fault.into()),
            }
        }

        Ok(reopened)
    }
}

use std::sync::Arc;

use binding::stored_pages::StoredPages;
use echoes::derivation::{Claim, DueAccount};
use echoes::ports::{BatchWriter, EchoAccountRepository, EchoPageRepository};
use echoes::versions::PipelineVersions;
use product_journal::clock::EpochMillis;
use sync_server::errors::StoreFault;
use sync_server::ports::store::{ReadTransaction, Store};

use crate::errors::{ActionFailure, CommitFailure};
use crate::transactions::commit_batch;

// Claims the page that is derived next, and charges its account before any of the work is asked for.
pub struct ClaimDerivation<S, T> {
    store: Arc<S>,
    tables: T,
}

impl<S, T> ClaimDerivation<S, T>
where
    S: Store,
    T: EchoAccountRepository<S::Read, Fault = StoreFault>
        + EchoPageRepository<S::Read, Fault = StoreFault>
        + BatchWriter<S::ProductStorage, Fault = StoreFault>,
{
    pub const ATTEMPTS: usize = 3;
    // How many accounts of the line are looked at together.
    pub const ACCOUNTS: usize = 20;

    pub fn new(store: Arc<S>, tables: T) -> ClaimDerivation<S, T> {
        ClaimDerivation { store, tables }
    }

    // The page claimed, or none where nobody has work to give now.
    pub async fn run(
        &self,
        versions: &PipelineVersions,
        now: EpochMillis,
    ) -> Result<Option<Claim>, ActionFailure> {
        for _ in 0..Self::ATTEMPTS {
            let mut read = self.store.read().await?;
            let epoch = read.find_epoch().await?;
            let Some(claim) = self.find_claim(&mut read, versions, now).await? else {
                return Ok(None);
            };
            drop(read);

            let account = StoredPages::account(claim.account().account())?;
            let write = self.store.write(&account, &epoch).await;
            match commit_batch(&self.tables, write, &claim.begin()).await {
                Ok(()) => return Ok(Some(claim)),
                // The page was saved or its account erased meanwhile, and the line is looked at again.
                Err(CommitFailure::Moved(_) | CommitFailure::Fenced | CommitFailure::Erased) => {}
                Err(CommitFailure::Store(fault)) => return Err(fault.into()),
            }
        }

        Err(ActionFailure::Contended {
            attempts: Self::ATTEMPTS,
        })
    }

    // The first claim the line has to give, a few of its accounts at a time.
    async fn find_claim(
        &self,
        read: &mut S::Read,
        versions: &PipelineVersions,
        now: EpochMillis,
    ) -> Result<Option<Claim>, StoreFault> {
        let mut offset = 0;
        loop {
            let waiting = self.tables.find_waiting(read, now, offset, Self::ACCOUNTS).await?;
            if waiting.is_empty() {
                return Ok(None);
            }
            offset += waiting.len();

            let mut line = Vec::new();
            for account in waiting {
                let owed = self.tables.find_owed(read, account.account(), versions, now).await?;
                line.push(DueAccount::new(account, owed));
            }

            if let Some(claim) = DueAccount::claim_first(line, versions, now) {
                return Ok(Some(claim));
            }
        }
    }
}

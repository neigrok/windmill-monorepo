use std::sync::Arc;

use domain::batch::{Batch, VersionedBatch};
use domain::errors::BatchError;
use domain::refresh::ListingRefresh;
use domain::repositories::{BatchWriter, RefreshRepository};
use domain::time::EpochMillis;
use sync_server::errors::StoreFault;
use sync_server::ports::store::Store;

use crate::errors::RefreshFailure;
use crate::transactions::commit_batch;

// A worker takes the longest stale listing for its lease: the claim is a versioned save, so of two workers that
// found one refresh one claims it and the other looks again.
pub struct ClaimListingRefresh<S, R, W> {
    store: Arc<S>,
    refreshes: R,
    writer: W,
}

impl<S, R, W> ClaimListingRefresh<S, R, W>
where
    S: Store,
    R: RefreshRepository<S::Read, Fault = StoreFault>,
    W: BatchWriter<S::ProductStorage, Fault = StoreFault>,
{
    pub const ATTEMPTS: usize = 3;

    pub fn new(store: Arc<S>, refreshes: R, writer: W) -> Self {
        Self {
            store,
            refreshes,
            writer,
        }
    }

    // The refresh claimed, or none where every one is fresh or held.
    pub async fn run(&self, now: EpochMillis) -> Result<Option<ListingRefresh>, RefreshFailure> {
        for _ in 0..Self::ATTEMPTS {
            let mut read = self.store.read().await?;
            let claimable = self.refreshes.find_claimable(&mut read, now, 1).await?;
            drop(read);

            let Some(refresh) = claimable.into_iter().next() else {
                return Ok(None);
            };
            let claimed = refresh.claim(now)?;

            let mut batch = VersionedBatch::new(Batch::new());
            batch.save_refresh(claimed);

            let write = self.store.maintain().await?;
            match commit_batch(&self.writer, write, &batch).await {
                Ok(()) => return Ok(Some(claimed)),
                Err(BatchError::Conflict(_)) => continue,
                Err(BatchError::Fault(fault)) => return Err(fault.into()),
            }
        }

        Err(RefreshFailure::Contended {
            tree: None,
            attempts: Self::ATTEMPTS,
        })
    }
}

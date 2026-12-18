use domain::batch::Batch;
use domain::errors::{BatchError, OptimisticLockingError};
use domain::ids::{AccountId, TreeId, TreeSeq};
use domain::repositories::BatchWriter;
use sync_server::errors::StoreFault;

use crate::activity::PgActivity;
use crate::forks::PgForks;
use crate::listings::PgListings;
use crate::refreshes::PgRefreshes;
use crate::schema::PgHandle;

// Writes a batch through each table's repository: the versioned saves first, so a conflict refuses the batch before
// anything else is written, then every table's rows, then the marks, which are news to whatever was saved, and last
// what purges and erasures take.
pub struct PgBatchWriter {
    activity: PgActivity,
    forks: PgForks,
    listings: PgListings,
    refreshes: PgRefreshes,
}

impl PgBatchWriter {
    pub fn new(
        activity: PgActivity,
        forks: PgForks,
        listings: PgListings,
        refreshes: PgRefreshes,
    ) -> PgBatchWriter {
        PgBatchWriter {
            activity,
            forks,
            listings,
            refreshes,
        }
    }

    // A writer over roadmap's own tables.
    pub fn tables() -> PgBatchWriter {
        PgBatchWriter::new(
            PgActivity::new(),
            PgForks::new(),
            PgListings::new(),
            PgRefreshes::new(),
        )
    }
}

impl<H: PgHandle> BatchWriter<H> for PgBatchWriter {
    type Fault = StoreFault;

    async fn apply(&self, handle: &mut H, batch: &Batch) -> Result<(), BatchError<StoreFault>> {
        let connection = handle.connection();

        for refresh in batch.refreshes().values() {
            let saved =
                self.refreshes.save(connection, refresh).await.map_err(BatchError::Fault)?;
            if !saved {
                let conflict = OptimisticLockingError::new(refresh.tree(), refresh.version());
                return Err(BatchError::Conflict(conflict));
            }
        }

        let removed_activity: Vec<(TreeId, TreeSeq)> =
            batch.activity().iter().filter(|(_, row)| row.is_none()).map(|(key, _)| *key).collect();
        let put_activity: Vec<_> = batch.activity().values().flatten().collect();
        self.activity.remove(connection, &removed_activity).await.map_err(BatchError::Fault)?;
        self.activity.put(connection, &put_activity).await.map_err(BatchError::Fault)?;

        let removed_forks: Vec<TreeId> = batch
            .forks()
            .iter()
            .filter(|(_, fork)| fork.is_none())
            .map(|(fork, _)| *fork)
            .collect();
        let put_forks: Vec<_> = batch.forks().values().flatten().collect();
        self.forks.remove(connection, &removed_forks).await.map_err(BatchError::Fault)?;
        self.forks.put(connection, &put_forks).await.map_err(BatchError::Fault)?;

        let removed_listings: Vec<TreeId> = batch
            .listings()
            .iter()
            .filter(|(_, listing)| listing.is_none())
            .map(|(tree, _)| *tree)
            .collect();
        let put_listings: Vec<_> = batch.listings().values().flatten().collect();
        self.listings.remove(connection, &removed_listings).await.map_err(BatchError::Fault)?;
        self.listings.put(connection, &put_listings).await.map_err(BatchError::Fault)?;

        let marks: Vec<_> =
            batch.stale().iter().map(|(tree, staleness)| (*tree, *staleness)).collect();
        self.refreshes.mark_stale(connection, &marks).await.map_err(BatchError::Fault)?;

        let purged: Vec<TreeId> = batch.purged().iter().copied().collect();
        if !purged.is_empty() {
            self.activity.purge(connection, &purged).await.map_err(BatchError::Fault)?;
            self.forks.remove(connection, &purged).await.map_err(BatchError::Fault)?;
            self.listings.remove(connection, &purged).await.map_err(BatchError::Fault)?;
            self.refreshes.purge(connection, &purged).await.map_err(BatchError::Fault)?;
        }

        let erased: Vec<&AccountId> = batch.erased().iter().collect();
        self.listings.erase(connection, &erased).await.map_err(BatchError::Fault)?;
        self.forks.erase(connection, &erased).await.map_err(BatchError::Fault)?;

        Ok(())
    }
}

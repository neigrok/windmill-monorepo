use std::collections::{BTreeMap, BTreeSet};

use domain::batch::{Batch, VersionedBatch};
use domain::errors::{BatchError, OptimisticLockingError};
use domain::ids::{AccountId, TreeId, TreeSeq};
use domain::repositories::BatchWriter;
use sqlx::PgConnection;
use sync_postgres::store::PgHandle;
use sync_server::errors::StoreFault;

use crate::activity::PgActivity;
use crate::blocks::PgBlocks;
use crate::closed_roadmaps::PgClosedRoadmaps;
use crate::forks::PgForks;
use crate::listings::PgListings;
use crate::refreshes::PgRefreshes;

// Writes a batch through each table's repository, every refresh row in tree order so no two writers wait in a circle.
pub struct PgBatchWriter {
    activity: PgActivity,
    forks: PgForks,
    listings: PgListings,
    blocks: PgBlocks,
    closed_roadmaps: PgClosedRoadmaps,
    refreshes: PgRefreshes,
}

impl PgBatchWriter {
    pub fn new(
        activity: PgActivity,
        forks: PgForks,
        listings: PgListings,
        blocks: PgBlocks,
        closed_roadmaps: PgClosedRoadmaps,
        refreshes: PgRefreshes,
    ) -> PgBatchWriter {
        PgBatchWriter {
            activity,
            forks,
            listings,
            blocks,
            closed_roadmaps,
            refreshes,
        }
    }

    // A writer over roadmap's own tables.
    pub fn tables() -> PgBatchWriter {
        PgBatchWriter::new(
            PgActivity::new(),
            PgForks::new(),
            PgListings::new(),
            PgBlocks::new(),
            PgClosedRoadmaps::new(),
            PgRefreshes::new(),
        )
    }

    // Every table's rows but the refreshes': activity, forks, listings, blocks and closings, then what purges and erasures take.
    pub async fn write_rows(
        &self,
        connection: &mut PgConnection,
        batch: &Batch,
    ) -> Result<(), StoreFault> {
        let removed_activity: Vec<(TreeId, TreeSeq)> =
            batch.activity().iter().filter(|(_, row)| row.is_none()).map(|(key, _)| *key).collect();
        let put_activity: Vec<_> = batch.activity().values().flatten().collect();
        self.activity.remove(connection, &removed_activity).await?;
        self.activity.put(connection, &put_activity).await?;

        let removed_forks: Vec<TreeId> = batch
            .forks()
            .iter()
            .filter(|(_, fork)| fork.is_none())
            .map(|(fork, _)| *fork)
            .collect();
        let put_forks: Vec<_> = batch.forks().values().flatten().collect();
        self.forks.remove(connection, &removed_forks).await?;
        self.forks.put(connection, &put_forks).await?;

        let removed_listings: Vec<TreeId> = batch
            .listings()
            .iter()
            .filter(|(_, listing)| listing.is_none())
            .map(|(tree, _)| *tree)
            .collect();
        let put_listings: Vec<_> = batch.listings().values().flatten().collect();
        self.listings.remove(connection, &removed_listings).await?;
        self.listings.put(connection, &put_listings).await?;

        self.blocks.remove(connection, batch.unblocked()).await?;
        self.blocks.put(connection, batch.blocks()).await?;

        self.closed_roadmaps.remove(connection, batch.reopened()).await?;
        self.closed_roadmaps.put(connection, batch.closed()).await?;

        let purged: Vec<TreeId> = batch.purged().iter().copied().collect();
        if !purged.is_empty() {
            self.activity.purge(connection, &purged).await?;
            self.forks.remove(connection, &purged).await?;
            self.listings.remove(connection, &purged).await?;
            self.closed_roadmaps.remove(connection, batch.purged()).await?;
            self.refreshes.purge(connection, &purged).await?;
        }

        let erased: Vec<&AccountId> = batch.erased().iter().collect();
        self.listings.erase(connection, &erased).await?;
        self.blocks.erase(connection, &erased).await?;
        self.closed_roadmaps.erase(connection, &erased).await?;

        Ok(())
    }

    // How many rows each of roadmap's tables holds, by its name: a copy fills them while they hold none.
    pub async fn count_rows(
        &self,
        connection: &mut PgConnection,
    ) -> Result<BTreeMap<&'static str, u64>, StoreFault> {
        Ok(BTreeMap::from([
            ("roadmap.activity", self.activity.count(connection).await?),
            ("roadmap.blocks", self.blocks.count(connection).await?),
            (
                "roadmap.closed_roadmaps",
                self.closed_roadmaps.count(connection).await?,
            ),
            ("roadmap.forks", self.forks.count(connection).await?),
            ("roadmap.listings", self.listings.count(connection).await?),
            ("roadmap.refreshes", self.refreshes.count(connection).await?),
        ]))
    }
}

impl<H: PgHandle> BatchWriter<H> for PgBatchWriter {
    type Fault = StoreFault;

    async fn write(&self, handle: &mut H, batch: &Batch) -> Result<(), StoreFault> {
        let connection = handle.connection();

        let marks: Vec<_> =
            batch.stale().iter().map(|(tree, staleness)| (*tree, *staleness)).collect();
        self.refreshes.mark_stale(connection, &marks).await?;

        self.write_rows(connection, batch).await
    }

    async fn save(
        &self,
        handle: &mut H,
        saved: &VersionedBatch,
    ) -> Result<(), BatchError<StoreFault>> {
        let connection = handle.connection();
        let batch = saved.batch();

        let saved_trees = saved.refreshes().keys();
        let forgotten_trees = saved.forgotten().keys();
        let marked_trees = batch.stale().keys();
        let refreshed_rows: BTreeSet<TreeId> =
            saved_trees.chain(forgotten_trees).chain(marked_trees).copied().collect();
        for tree in refreshed_rows {
            if let Some(refresh) = saved.refreshes().get(&tree) {
                let stood =
                    self.refreshes.save(connection, refresh).await.map_err(BatchError::Fault)?;
                if !stood {
                    let conflict = OptimisticLockingError::new(tree, refresh.version());
                    return Err(BatchError::Conflict(conflict));
                }
            }
            if let Some(refresh) = saved.forgotten().get(&tree) {
                let stood =
                    self.refreshes.delete(connection, refresh).await.map_err(BatchError::Fault)?;
                if !stood {
                    let conflict = OptimisticLockingError::new(tree, refresh.version());
                    return Err(BatchError::Conflict(conflict));
                }
            }
            if let Some(&staleness) = batch.stale().get(&tree) {
                let mark = [(tree, staleness)];
                self.refreshes.mark_stale(connection, &mark).await.map_err(BatchError::Fault)?;
            }
        }

        self.write_rows(connection, batch).await.map_err(BatchError::Fault)
    }
}

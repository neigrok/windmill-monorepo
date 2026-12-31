use std::collections::BTreeSet;

use domain::batch::{Batch, VersionedBatch};
use domain::errors::{BatchError, OptimisticLockingError, VersionedRow};
use domain::ids::{AccountId, TreeId, TreeSeq};
use domain::repositories::BatchWriter;
use sqlx::PgConnection;
use sync_postgres::store::PgHandle;
use sync_server::errors::StoreFault;

use crate::activity::PgActivity;
use crate::agents::PgAgents;
use crate::assignments::PgAssignments;
use crate::forks::PgForks;
use crate::listings::PgListings;
use crate::refreshes::PgRefreshes;

// Writes a batch through each table's repository, every refresh row in tree order so no two writers wait in a circle.
pub struct PgBatchWriter {
    activity: PgActivity,
    forks: PgForks,
    listings: PgListings,
    refreshes: PgRefreshes,
    agents: PgAgents,
    assignments: PgAssignments,
}

impl PgBatchWriter {
    pub fn new(
        activity: PgActivity,
        forks: PgForks,
        listings: PgListings,
        refreshes: PgRefreshes,
        agents: PgAgents,
        assignments: PgAssignments,
    ) -> PgBatchWriter {
        PgBatchWriter {
            activity,
            forks,
            listings,
            refreshes,
            agents,
            assignments,
        }
    }

    // A writer over roadmap's own tables.
    pub fn tables() -> PgBatchWriter {
        PgBatchWriter::new(
            PgActivity::new(),
            PgForks::new(),
            PgListings::new(),
            PgRefreshes::new(),
            PgAgents::new(),
            PgAssignments::new(),
        )
    }

    // Every table's rows but the refreshes': activity, forks and listings, then what purges and erasures take.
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

        let purged: Vec<TreeId> = batch.purged().iter().copied().collect();
        if !purged.is_empty() {
            self.activity.purge(connection, &purged).await?;
            self.forks.remove(connection, &purged).await?;
            self.listings.remove(connection, &purged).await?;
            self.refreshes.purge(connection, &purged).await?;
            self.assignments.purge(connection, &purged).await?;
        }

        let erased: Vec<&AccountId> = batch.erased().iter().collect();
        self.listings.erase(connection, &erased).await?;
        self.agents.erase(connection, &erased).await?;
        self.assignments.erase(connection, &erased).await?;

        Ok(())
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

        // The agents that go make the places of those that come.
        for agent in saved.forgotten_agents().values() {
            let stood = self.agents.delete(connection, agent).await.map_err(BatchError::Fault)?;
            if !stood {
                let conflict = OptimisticLockingError::new(VersionedRow::Agent, agent.version());
                return Err(BatchError::Conflict(conflict));
            }
        }
        for agent in saved.agents().values() {
            let stood = self.agents.save(connection, agent).await.map_err(BatchError::Fault)?;
            if !stood {
                let conflict = OptimisticLockingError::new(VersionedRow::Agent, agent.version());
                return Err(BatchError::Conflict(conflict));
            }
        }

        // A step that goes from one agent to another is forgotten before it is taken.
        for (place, assignment) in saved.forgotten_assignments() {
            let stood =
                self.assignments.delete(connection, assignment).await.map_err(BatchError::Fault)?;
            if !stood {
                let row = VersionedRow::Assignment(place.tree());
                let conflict = OptimisticLockingError::new(row, assignment.version());
                return Err(BatchError::Conflict(conflict));
            }
        }
        for (place, assignment) in saved.assignments() {
            let stood =
                self.assignments.insert(connection, assignment).await.map_err(BatchError::Fault)?;
            if !stood {
                let row = VersionedRow::Assignment(place.tree());
                let conflict = OptimisticLockingError::new(row, assignment.version());
                return Err(BatchError::Conflict(conflict));
            }
        }

        let saved_trees = saved.refreshes().keys();
        let forgotten_trees = saved.forgotten_refreshes().keys();
        let marked_trees = batch.stale().keys();
        let refreshed_rows: BTreeSet<TreeId> =
            saved_trees.chain(forgotten_trees).chain(marked_trees).copied().collect();
        for tree in refreshed_rows {
            if let Some(refresh) = saved.refreshes().get(&tree) {
                let stood =
                    self.refreshes.save(connection, refresh).await.map_err(BatchError::Fault)?;
                if !stood {
                    let row = VersionedRow::Refresh(tree);
                    let conflict = OptimisticLockingError::new(row, Some(refresh.version()));
                    return Err(BatchError::Conflict(conflict));
                }
            }
            if let Some(refresh) = saved.forgotten_refreshes().get(&tree) {
                let stood =
                    self.refreshes.delete(connection, refresh).await.map_err(BatchError::Fault)?;
                if !stood {
                    let row = VersionedRow::Refresh(tree);
                    let conflict = OptimisticLockingError::new(row, Some(refresh.version()));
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

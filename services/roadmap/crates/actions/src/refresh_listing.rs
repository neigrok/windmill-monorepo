use std::sync::Arc;

use binding::codec::RecordCodec;
use binding::stored_account::StoredAccount;
use domain::errors::BatchError;
use domain::ids::TreeId;
use domain::repositories::{BatchWriter, ForkRepository, RefreshRepository};
use sync_server::errors::{OpenError, StoreFault};
use sync_server::ports::store::{ReadTransaction, Store};

use crate::errors::RefreshFailure;
use crate::transactions::commit_batch;

// A stale listing refreshed from one read of its owner's account and written under the owner's write, so the refresh
// waits for an erasure in flight and none is written once it has closed the account: a tree with no scope left, or
// an owner erased, is unlisted under a maintenance write instead. A refresh another worker or a commit moved since it
// was read runs again.
pub struct RefreshListing<S, R, F, W> {
    store: Arc<S>,
    codec: Arc<RecordCodec>,
    refreshes: R,
    forks: F,
    writer: W,
}

impl<S, R, F, W> RefreshListing<S, R, F, W>
where
    S: Store,
    R: RefreshRepository<S::Read, Fault = StoreFault>,
    F: ForkRepository<S::Read, Fault = StoreFault>,
    W: BatchWriter<S::ProductStorage, Fault = StoreFault>,
{
    pub const ATTEMPTS: usize = 3;

    pub fn new(store: Arc<S>, codec: Arc<RecordCodec>, refreshes: R, forks: F, writer: W) -> Self {
        Self {
            store,
            codec,
            refreshes,
            forks,
            writer,
        }
    }

    pub async fn run(&self, tree: TreeId) -> Result<(), RefreshFailure> {
        for _ in 0..Self::ATTEMPTS {
            let mut read = self.store.read().await?;
            let Some(refresh) = self.refreshes.find(&mut read, tree).await? else {
                return Ok(());
            };
            if refresh.is_fresh() {
                return Ok(());
            }

            let epoch = read.find_epoch().await?;
            let heads = read.find_scopes(&[self.codec.tree_scope(tree)]).await?;
            let (write, batch) = match heads.first() {
                None => {
                    drop(read);
                    (self.store.maintain().await?, refresh.unlist())
                }
                Some(head) => {
                    let owner = head.owner().clone();
                    let stored = StoredAccount::find(&self.codec, &mut read, &owner).await?;
                    let forks = self.forks.count_by_source(&mut read, tree).await?;
                    drop(read);

                    let refreshed =
                        refresh.refresh(stored.account(), forks, stored.edited_at(tree));
                    match self.store.write(&owner, &epoch).await {
                        Ok(write) => (write, refreshed),
                        Err(OpenError::Erased) => (self.store.maintain().await?, refresh.unlist()),
                        Err(OpenError::Store(fault)) => return Err(fault.into()),
                    }
                }
            };

            match commit_batch(&self.writer, write, &batch).await {
                Ok(()) => return Ok(()),
                Err(BatchError::Conflict(_)) => continue,
                Err(BatchError::Fault(fault)) => return Err(fault.into()),
            }
        }

        Err(RefreshFailure::Contended {
            tree: Some(tree),
            attempts: Self::ATTEMPTS,
        })
    }
}

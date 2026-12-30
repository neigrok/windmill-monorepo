use std::sync::Arc;

use binding::calls::settle_reach::ReachCall;
use binding::codec::RecordCodec;
use binding::stored_account::StoredAccount;
use binding::stored_tree::StoredTree;
use domain::batch::Batch;
use domain::branches::Branches;
use domain::closed_roadmaps::{ClosedRoadmap, ClosedRoots};
use domain::ids::TreeId;
use domain::repositories::BatchWriter;
use domain::time::EpochMillis;
use sync_server::errors::{OpenError, StoreFault};
use sync_server::ports::clock::Clock;
use sync_server::ports::store::{ReadTransaction, Store};
use sync_server::threads::CallCeiling;

use crate::calls::ServerCalls;
use crate::errors::ClosingFailure;
use crate::transactions::write_batch;

// Closes the roadmap a report named, whole from its root: its owner's alone, whatever they share, until it is opened again.
pub struct CloseRoadmap<S, C, W> {
    store: Arc<S>,
    calls: C,
    codec: Arc<RecordCodec>,
    writer: W,
    clock: Arc<dyn Clock>,
    ceiling: Arc<CallCeiling>,
}

impl<S, C, W> CloseRoadmap<S, C, W>
where
    S: Store,
    C: ServerCalls,
    W: BatchWriter<S::ProductStorage, Fault = StoreFault>,
{
    pub fn new(
        store: Arc<S>,
        calls: C,
        codec: Arc<RecordCodec>,
        writer: W,
        clock: Arc<dyn Clock>,
        ceiling: Arc<CallCeiling>,
    ) -> Self {
        Self {
            store,
            calls,
            codec,
            writer,
            clock,
            ceiling,
        }
    }

    // The closing stands before its call, so a call cut short leaves nothing the owner can open; closed again, it ends.
    pub async fn run(&self, tree: TreeId) -> Result<(), ClosingFailure> {
        let Some(place) = self.ceiling.take() else {
            return Err(ClosingFailure::Crowded {
                most: self.ceiling.most(),
            });
        };

        let mut read = self.store.read().await?;
        let epoch = read.find_epoch().await?;
        let Some(stored) = StoredTree::find(&self.codec, &mut read, tree).await? else {
            return Err(ClosingFailure::NoSuchTree(tree));
        };
        let trees = StoredAccount::find_trees(&self.codec, &mut read, stored.owner()).await?;
        drop(read);

        let root = Branches::new(trees.iter().collect()).root(tree);
        let owner = stored.head().owner();
        let at = EpochMillis::new(self.clock.now().get());
        let closed = ClosedRoadmap::new(root, owner.clone(), at);

        let write = match self.store.write(stored.owner(), &epoch).await {
            Ok(write) => write,
            Err(OpenError::Erased) => return Err(ClosingFailure::NoSuchTree(tree)),
            Err(OpenError::Store(fault)) => return Err(fault.into()),
        };
        let mut batch = Batch::new();
        batch.close_roadmap(closed.clone());
        write_batch(&self.writer, write, &batch).await?;

        let call = ReachCall::new(&self.codec, root, ClosedRoots::new(&[closed]));
        let called = self.calls.call(owner, None, Arc::new(call), place).await?;
        ClosingFailure::unless_done(root, called)
    }
}

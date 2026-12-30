use std::sync::Arc;

use binding::calls::settle_reach::ReachCall;
use binding::codec::RecordCodec;
use binding::stored_account::StoredAccount;
use binding::stored_tree::StoredTree;
use domain::batch::Batch;
use domain::branches::Branches;
use domain::closed_roadmaps::ClosedRoots;
use domain::ids::TreeId;
use domain::repositories::BatchWriter;
use sync_server::errors::{OpenError, StoreFault};
use sync_server::ports::store::{ReadTransaction, Store};
use sync_server::threads::CallCeiling;

use crate::calls::ServerCalls;
use crate::errors::ClosingFailure;
use crate::transactions::write_batch;

// Opens a closed roadmap again: it is shown as far as its owner's visibility says now, and the owner decides from here on.
pub struct ReopenRoadmap<S, C, W> {
    store: Arc<S>,
    calls: C,
    codec: Arc<RecordCodec>,
    writer: W,
    ceiling: Arc<CallCeiling>,
}

impl<S, C, W> ReopenRoadmap<S, C, W>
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
        ceiling: Arc<CallCeiling>,
    ) -> Self {
        Self {
            store,
            calls,
            codec,
            writer,
            ceiling,
        }
    }

    // One that is not closed stays as it is, and one whose opening was cut short ends it.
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

        let write = match self.store.write(stored.owner(), &epoch).await {
            Ok(write) => write,
            Err(OpenError::Erased) => return Err(ClosingFailure::NoSuchTree(tree)),
            Err(OpenError::Store(fault)) => return Err(fault.into()),
        };
        let mut batch = Batch::new();
        batch.reopen_roadmap(root);
        write_batch(&self.writer, write, &batch).await?;

        let call = ReachCall::new(&self.codec, root, ClosedRoots::default());
        let called = self.calls.call(stored.head().owner(), None, Arc::new(call), place).await?;
        ClosingFailure::unless_done(root, called)
    }
}

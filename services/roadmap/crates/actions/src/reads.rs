use std::future::Future;
use std::sync::Arc;

use binding::codec::RecordCodec;
use domain::blocks::Blocks;
use domain::ids::{AccountId, TreeId};
use domain::plans::planned::Caller;
use domain::reads::head::Around;
use domain::reads::reading::TreeRead;
use domain::reads::summaries::TreeSummaries;
use domain::repositories::BlockRepository;
use sync_server::errors::StoreFault;
use sync_server::ports::store::Store;

use crate::errors::ReadFailure;
use crate::find_blocks::FindBlocks;
use crate::list_trees::ListTrees;
use crate::read_tree::ReadTree;

// What the doors read through, whatever store the read actions read: the port a door holds them by.
pub trait Reads: Send + Sync {
    // The blocks an account holds, which its caller reads by.
    fn find_blocks(
        &self,
        account: &AccountId,
    ) -> impl Future<Output = Result<Blocks, ReadFailure>> + Send;

    fn read_tree(
        &self,
        caller: &Caller,
        tree: TreeId,
        around: Around,
    ) -> impl Future<Output = Result<TreeRead, ReadFailure>> + Send;

    fn list_trees(
        &self,
        caller: &Caller,
    ) -> impl Future<Output = Result<TreeSummaries, ReadFailure>> + Send;
}

// The read actions over one store.
pub struct StoreReads<S, B> {
    find_blocks: FindBlocks<S, B>,
    read_tree: ReadTree<S>,
    list_trees: ListTrees<S>,
}

impl<S: Store, B: BlockRepository<S::Read, Fault = StoreFault>> StoreReads<S, B> {
    pub fn new(store: Arc<S>, codec: Arc<RecordCodec>, blocks: B) -> Self {
        Self {
            find_blocks: FindBlocks::new(Arc::clone(&store), blocks),
            read_tree: ReadTree::new(Arc::clone(&store), Arc::clone(&codec)),
            list_trees: ListTrees::new(store, codec),
        }
    }
}

impl<S: Store, B: BlockRepository<S::Read, Fault = StoreFault>> Reads for StoreReads<S, B> {
    async fn find_blocks(&self, account: &AccountId) -> Result<Blocks, ReadFailure> {
        Ok(self.find_blocks.run(account).await?)
    }

    fn read_tree(
        &self,
        caller: &Caller,
        tree: TreeId,
        around: Around,
    ) -> impl Future<Output = Result<TreeRead, ReadFailure>> + Send {
        self.read_tree.run(caller, tree, around)
    }

    fn list_trees(
        &self,
        caller: &Caller,
    ) -> impl Future<Output = Result<TreeSummaries, ReadFailure>> + Send {
        self.list_trees.run(caller)
    }
}

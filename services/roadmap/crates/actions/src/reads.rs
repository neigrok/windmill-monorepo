use std::future::Future;
use std::sync::Arc;

use binding::codec::RecordCodec;
use product_roadmap::ids::TreeId;
use product_roadmap::plans::planned::Caller;
use product_roadmap::reads::head::Around;
use product_roadmap::reads::reading::TreeRead;
use product_roadmap::reads::summaries::TreeSummaries;
use sync_server::ports::store::Store;

use crate::errors::ReadFailure;
use crate::list_trees::ListTrees;
use crate::read_tree::ReadTree;

// What the doors read through, whatever store the read actions read: the port a door holds them by.
pub trait Reads: Send + Sync {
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
pub struct StoreReads<S> {
    read_tree: ReadTree<S>,
    list_trees: ListTrees<S>,
}

impl<S: Store> StoreReads<S> {
    pub fn new(store: Arc<S>, codec: Arc<RecordCodec>) -> Self {
        Self {
            read_tree: ReadTree::new(Arc::clone(&store), Arc::clone(&codec)),
            list_trees: ListTrees::new(store, codec),
        }
    }
}

impl<S: Store> Reads for StoreReads<S> {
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

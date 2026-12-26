use std::sync::Arc;

use binding::codec::RecordCodec;
use binding::stored_neighbourhood::StoredNeighbourhood;
use binding::stored_tree::StoredTree;
use product_roadmap::ids::TreeId;
use product_roadmap::reads::neighbourhood::Reach;
use product_roadmap::reads::progress::ShownProgress;
use product_roadmap::reads::reader::Reader;
use sync_server::ports::store::Store;

use crate::errors::ReadFailure;

// A roadmap's progress as its reader is shown it, from one snapshot: its keyed reads decide, then what it rests on is read.
pub struct ReadProgress<S> {
    store: Arc<S>,
    codec: Arc<RecordCodec>,
}

impl<S: Store> ReadProgress<S> {
    pub fn new(store: Arc<S>, codec: Arc<RecordCodec>) -> Self {
        Self { store, codec }
    }

    pub async fn run(&self, reader: &Reader, tree: TreeId) -> Result<ShownProgress, ReadFailure> {
        let mut read = self.store.read().await?;
        let Some(stored) = StoredTree::find(&self.codec, &mut read, tree).await? else {
            return Err(ReadFailure::NoSuchTree(tree));
        };
        if !stored.head().is_readable_by(reader) {
            return Err(ReadFailure::NoSuchTree(tree));
        }

        let owner = stored.owner();
        let neighbourhood =
            StoredNeighbourhood::find(&self.codec, &mut read, owner, tree, Reach::Tree).await?;
        drop(read);

        let Some(shown) = ShownProgress::new(neighbourhood.account(), tree, reader) else {
            return Err(ReadFailure::NoSuchTree(tree));
        };

        Ok(shown)
    }
}

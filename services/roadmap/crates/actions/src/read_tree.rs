use std::sync::Arc;

use binding::codec::RecordCodec;
use binding::stored_account::{AccountRead, StoredAccount};
use binding::stored_marks::StoredMarks;
use binding::stored_neighbourhood::StoredNeighbourhood;
use binding::stored_tree::StoredTree;
use product_roadmap::ids::TreeId;
use product_roadmap::plans::planned::Caller;
use product_roadmap::reads::head::Around;
use product_roadmap::reads::neighbourhood::Reach;
use product_roadmap::reads::reading::TreeRead;
use sync_server::ports::store::{ReadTransaction, Store};

use crate::errors::ReadFailure;

// One roadmap as its caller reads it from one snapshot: its keyed reads decide, then what it rests on is read.
pub struct ReadTree<S> {
    store: Arc<S>,
    codec: Arc<RecordCodec>,
}

impl<S: Store> ReadTree<S> {
    pub fn new(store: Arc<S>, codec: Arc<RecordCodec>) -> Self {
        Self { store, codec }
    }

    pub async fn run(
        &self,
        caller: &Caller,
        tree: TreeId,
        asked: Around,
    ) -> Result<TreeRead, ReadFailure> {
        let mut read = self.store.read().await?;
        let tree_read = self.run_in(&mut read, caller, tree, asked).await?;
        drop(read);

        Ok(tree_read)
    }

    // The same read in a transaction it is handed, which a tool proving what it wrote reads before it commits.
    pub async fn run_in<R: ReadTransaction>(
        &self,
        read: &mut R,
        caller: &Caller,
        tree: TreeId,
        asked: Around,
    ) -> Result<TreeRead, ReadFailure> {
        let Some(stored) = StoredTree::find(&self.codec, read, tree).await? else {
            return Err(ReadFailure::NoSuchTree(tree));
        };
        let head = stored.head();
        if !head.is_readable_by(&caller.reader()) {
            return Err(ReadFailure::NoSuchTree(tree));
        }

        let account = match head.around(caller, asked) {
            Around::Tree => {
                let owner = stored.owner();
                let neighbourhood =
                    StoredNeighbourhood::find(&self.codec, read, owner, tree, Reach::Tree).await?;
                neighbourhood.into_account()
            }
            Around::Account => {
                let taken = AccountRead::RoadmapsAndFolders;
                let whole = StoredAccount::find(&self.codec, read, stored.owner(), taken).await?;
                whole.into_account()
            }
        };
        let Some(tree_read) = TreeRead::new(account, caller, tree, head.seq()) else {
            return Err(ReadFailure::NoSuchTree(tree));
        };

        let own_marks = StoredMarks::find(&self.codec, read, caller.account(), tree).await?;

        Ok(tree_read.with_own_marks(own_marks.into_marks()))
    }
}

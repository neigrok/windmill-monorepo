use std::sync::Arc;

use binding::codec::RecordCodec;
use binding::stored_account::{AccountRead, StoredAccount};
use binding::stored_marks::StoredMarks;
use binding::stored_tree::StoredTree;
use domain::ids::TreeId;
use domain::plans::planned::Caller;
use domain::reads::head::Around;
use domain::reads::reading::TreeRead;
use sync_server::ports::store::Store;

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
        let Some(stored) = StoredTree::find(&self.codec, &mut read, tree).await? else {
            return Err(ReadFailure::NoSuchTree(tree));
        };
        let head = stored.head();
        if !head.is_readable_by(caller) {
            return Err(ReadFailure::NoSuchTree(tree));
        }

        let account = match head.around(caller, asked) {
            Around::Tree => stored.around(&self.codec, &mut read).await?,
            Around::Account => {
                let taken = AccountRead::RoadmapsAndFolders;
                let whole =
                    StoredAccount::find(&self.codec, &mut read, stored.owner(), taken).await?;
                whole.into_account()
            }
        };
        let Some(tree_read) = TreeRead::new(account, caller, tree, head.seq()) else {
            return Err(ReadFailure::NoSuchTree(tree));
        };

        let own_marks = StoredMarks::find(&self.codec, &mut read, caller.account(), tree).await?;
        drop(read);

        Ok(tree_read.with_own_marks(own_marks.into_marks()))
    }
}

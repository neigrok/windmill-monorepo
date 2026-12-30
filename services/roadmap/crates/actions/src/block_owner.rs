use std::sync::Arc;

use binding::codec::RecordCodec;
use binding::stored_tree::StoredTree;
use domain::batch::Batch;
use domain::blocks::Blocks;
use domain::errors::BlockError;
use domain::ids::{AccountId, TreeId};
use domain::reads::reader::Reader;
use domain::repositories::{BatchWriter, BlockRepository};
use domain::time::EpochMillis;
use sync_server::errors::{OpenError, StoreFault};
use sync_server::live::hub::LiveHub;
use sync_server::ports::clock::Clock;
use sync_server::ports::store::{
    AccountRepository, AccountState, ReadTransaction, Store, WriteTransaction,
};

use crate::errors::BlockFailure;
use crate::transactions::write_batch;

// Blocks whoever owns a roadmap its reader names; pressed there again it changes nothing.
pub struct BlockOwner<S, B, W> {
    store: Arc<S>,
    codec: Arc<RecordCodec>,
    blocks: B,
    writer: W,
    clock: Arc<dyn Clock>,
    hub: Arc<LiveHub>,
}

impl<S, B, W> BlockOwner<S, B, W>
where
    S: Store,
    B: BlockRepository<S::Read, Fault = StoreFault>,
    W: BatchWriter<S::ProductStorage, Fault = StoreFault>,
{
    pub fn new(
        store: Arc<S>,
        codec: Arc<RecordCodec>,
        blocks: B,
        writer: W,
        clock: Arc<dyn Clock>,
        hub: Arc<LiveHub>,
    ) -> Self {
        Self {
            store,
            codec,
            blocks,
            writer,
            clock,
            hub,
        }
    }

    pub async fn run(&self, account: &AccountId, tree: TreeId) -> Result<(), BlockFailure> {
        let no_such_tree = || BlockFailure::from(BlockError::NoSuchTree { tree });
        let Some(reader_account) = self.codec.engine_account(account) else {
            return Err(no_such_tree());
        };

        let mut read = self.store.read().await?;
        let epoch = read.find_epoch().await?;
        let stored = StoredTree::find(&self.codec, &mut read, tree).await?;
        let held = self.blocks.find_by_reader(&mut read, account).await?;
        drop(read);

        let reader = Reader::new(account.clone(), Blocks::new(held));
        let at = EpochMillis::new(self.clock.now().get());
        let head = stored.as_ref().map(StoredTree::head);
        let (Some(block), Some(stored)) = (reader.press_block(tree, head, at)?, &stored) else {
            return Ok(());
        };

        // Both accounts are held to the end, so no erasure of either misses the row: in id order, as two may block each other.
        let mut pair = [&reader_account, stored.owner()];
        pair.sort();
        let [first, second] = pair;
        let mut write = match self.store.write(first, &epoch).await {
            Ok(write) => write,
            Err(OpenError::Erased) => return Err(no_such_tree()),
            Err(OpenError::Store(fault)) => return Err(fault.into()),
        };
        let locked = write.accounts().lock(second).await;
        let state = match locked {
            Ok(()) => write.find_account_state(second).await,
            Err(fault) => Err(fault),
        };
        let refused = match state {
            Ok(AccountState::Open) => None,
            Ok(AccountState::Erased) => Some(no_such_tree()),
            Err(fault) => Some(fault.into()),
        };
        if let Some(refused) = refused {
            write.rollback().await?;
            return Err(refused);
        }

        let mut batch = Batch::new();
        batch.put_block(block);
        let written = write_batch(&self.writer, write, &batch).await;
        // A COMMIT that failed may stand all the same, so the sockets are closed either way.
        self.hub.change_access(&reader_account);

        Ok(written?)
    }
}

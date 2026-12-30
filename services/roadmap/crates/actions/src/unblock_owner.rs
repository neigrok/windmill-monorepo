use std::sync::Arc;

use binding::codec::RecordCodec;
use domain::batch::Batch;
use domain::blocks::Blocks;
use domain::ids::{AccountId, TreeId};
use domain::repositories::{BatchWriter, BlockRepository};
use sync_server::errors::{OpenError, StoreFault};
use sync_server::live::hub::LiveHub;
use sync_server::ports::store::{ReadTransaction, Store};

use crate::errors::BlockFailure;
use crate::transactions::write_batch;

// Takes back the block pressed on a roadmap, whatever has become of the roadmap; where none stands there is nothing to do.
pub struct UnblockOwner<S, B, W> {
    store: Arc<S>,
    codec: Arc<RecordCodec>,
    blocks: B,
    writer: W,
    hub: Arc<LiveHub>,
}

impl<S, B, W> UnblockOwner<S, B, W>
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
        hub: Arc<LiveHub>,
    ) -> Self {
        Self {
            store,
            codec,
            blocks,
            writer,
            hub,
        }
    }

    pub async fn run(&self, account: &AccountId, tree: TreeId) -> Result<(), BlockFailure> {
        let Some(reader_account) = self.codec.engine_account(account) else {
            return Ok(());
        };

        let mut read = self.store.read().await?;
        let epoch = read.find_epoch().await?;
        let held = self.blocks.find_by_reader(&mut read, account).await?;
        drop(read);

        let blocks = Blocks::new(held);
        let Some(block) = blocks.pressed_on(tree) else {
            return Ok(());
        };
        let mut batch = Batch::new();
        batch.remove_block(block.clone());

        let write = match self.store.write(&reader_account, &epoch).await {
            Ok(write) => write,
            // An erased account's blocks went with it.
            Err(OpenError::Erased) => return Ok(()),
            Err(OpenError::Store(fault)) => return Err(fault.into()),
        };
        let written = write_batch(&self.writer, write, &batch).await;
        // A COMMIT that failed may stand all the same, so the sockets are closed either way.
        self.hub.change_access(&reader_account);

        Ok(written?)
    }
}

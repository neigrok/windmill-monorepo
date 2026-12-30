use std::sync::Arc;

use binding::codec::RecordCodec;
use binding::stored_headings::StoredHeadings;
use domain::blocks::{BlockPage, Blocks};
use domain::ids::AccountId;
use domain::repositories::BlockRepository;
use domain::values::PageAsk;
use sync_server::errors::StoreFault;
use sync_server::ports::store::Store;

use crate::errors::BlockFailure;

// One page of an account's blocks, newest first, from one snapshot, each naming its roadmap while anybody may read that.
pub struct ListBlocks<S, B> {
    store: Arc<S>,
    codec: Arc<RecordCodec>,
    blocks: B,
}

impl<S: Store, B: BlockRepository<S::Read, Fault = StoreFault>> ListBlocks<S, B> {
    pub fn new(store: Arc<S>, codec: Arc<RecordCodec>, blocks: B) -> Self {
        Self {
            store,
            codec,
            blocks,
        }
    }

    pub async fn run(
        &self,
        account: &AccountId,
        asked: PageAsk,
    ) -> Result<BlockPage, BlockFailure> {
        let mut read = self.store.read().await?;
        let held = self.blocks.find_by_reader(&mut read, account).await?;
        let page = Blocks::new(held).page(asked);
        let headings = StoredHeadings::find(&self.codec, &mut read, &page.trees()).await?;
        drop(read);

        Ok(page.with_headings(headings.into_headings()))
    }
}

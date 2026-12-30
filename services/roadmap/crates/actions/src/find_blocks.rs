use std::sync::Arc;

use domain::blocks::Blocks;
use domain::ids::AccountId;
use domain::repositories::BlockRepository;
use sync_server::errors::StoreFault;
use sync_server::ports::store::Store;

// Every block an account holds, which makes it the reader its doors answer.
pub struct FindBlocks<S, B> {
    store: Arc<S>,
    blocks: B,
}

impl<S: Store, B: BlockRepository<S::Read, Fault = StoreFault>> FindBlocks<S, B> {
    pub fn new(store: Arc<S>, blocks: B) -> Self {
        Self { store, blocks }
    }

    pub async fn run(&self, reader: &AccountId) -> Result<Blocks, StoreFault> {
        let mut read = self.store.read().await?;
        let held = self.blocks.find_by_reader(&mut read, reader).await?;
        drop(read);

        Ok(Blocks::new(held))
    }
}

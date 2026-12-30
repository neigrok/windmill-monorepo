use std::sync::Arc;

use binding::codec::RecordCodec;
use binding::stored_account::{AccountRead, StoredAccount};
use product_roadmap::ids::TreeId;
use product_roadmap::plans::fork::ForkDescription;
use sync_server::ports::store::{ReadTransaction, Store};

use crate::errors::ReadFailure;

// What a fork link shows of its source before anyone signs up, read in one snapshot; none where nothing is open.
pub struct DescribeFork<S> {
    store: Arc<S>,
    codec: Arc<RecordCodec>,
}

impl<S: Store> DescribeFork<S> {
    pub fn new(store: Arc<S>, codec: Arc<RecordCodec>) -> Self {
        Self { store, codec }
    }

    pub async fn run(&self, source: TreeId) -> Result<Option<ForkDescription>, ReadFailure> {
        let mut read = self.store.read().await?;
        let heads = read.find_scopes(&[self.codec.tree_scope(source)]).await?;
        let Some(head) = heads.first() else {
            return Ok(None);
        };
        let owner = head.owner().clone();
        let stored =
            StoredAccount::find(&self.codec, &mut read, &owner, AccountRead::Roadmaps).await?;
        drop(read);

        Ok(ForkDescription::new(stored.account(), source))
    }
}

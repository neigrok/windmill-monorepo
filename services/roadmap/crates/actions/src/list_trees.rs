use std::collections::BTreeMap;
use std::sync::Arc;

use binding::codec::RecordCodec;
use binding::errors::StoredAccountError;
use binding::stored_account::{AccountRead, StoredAccount};
use domain::account::Account;
use domain::plans::planned::Caller;
use domain::reads::summaries::TreeSummaries;
use sync_server::ports::store::Store;

use crate::errors::ReadFailure;

// The caller's own top-level roadmaps, from one snapshot of his whole account.
pub struct ListTrees<S> {
    store: Arc<S>,
    codec: Arc<RecordCodec>,
}

impl<S: Store> ListTrees<S> {
    pub fn new(store: Arc<S>, codec: Arc<RecordCodec>) -> Self {
        Self { store, codec }
    }

    pub async fn run(&self, caller: &Caller) -> Result<TreeSummaries, ReadFailure> {
        let Some(owner) = self.codec.engine_account(caller.account()) else {
            let account = Account::new(caller.account().clone(), Vec::new(), Vec::new())
                .map_err(StoredAccountError::from)?;
            return Ok(TreeSummaries::new(&account, &BTreeMap::new()));
        };

        let mut read = self.store.read().await?;
        let taken = AccountRead::RoadmapsAndFolders;
        let stored = StoredAccount::find(&self.codec, &mut read, &owner, taken).await?;
        drop(read);

        Ok(TreeSummaries::new(stored.account(), stored.dates()))
    }
}

use std::collections::BTreeMap;
use std::sync::Arc;

use binding::codec::RecordCodec;
use binding::errors::StoredAccountError;
use binding::stored_account::{AccountRead, StoredAccount};
use product_roadmap::account::Account;
use product_roadmap::plans::planned::Caller;
use product_roadmap::reads::summaries::TreeSummaries;
use sync_server::ports::store::{ReadTransaction, Store};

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
        if self.codec.engine_account(caller.account()).is_none() {
            return Self::run_unheld(caller);
        }

        let mut read = self.store.read().await?;
        let summaries = self.run_in(&mut read, caller).await?;
        drop(read);

        Ok(summaries)
    }

    // The same read in a transaction it is handed, which a tool proving what it wrote reads before it commits.
    pub async fn run_in<R: ReadTransaction>(
        &self,
        read: &mut R,
        caller: &Caller,
    ) -> Result<TreeSummaries, ReadFailure> {
        let Some(owner) = self.codec.engine_account(caller.account()) else {
            return Self::run_unheld(caller);
        };

        let taken = AccountRead::RoadmapsAndFolders;
        let stored = StoredAccount::find(&self.codec, read, &owner, taken).await?;

        Ok(TreeSummaries::new(stored.account(), stored.dates()))
    }

    // A caller whose account the engine cannot hold lists no roadmap, with no read opened.
    pub fn run_unheld(caller: &Caller) -> Result<TreeSummaries, ReadFailure> {
        let account = Account::new(caller.account().clone(), Vec::new(), Vec::new())
            .map_err(StoredAccountError::from)?;

        Ok(TreeSummaries::new(&account, &BTreeMap::new()))
    }
}

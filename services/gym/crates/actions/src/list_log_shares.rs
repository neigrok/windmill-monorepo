use std::sync::Arc;

use binding::declarations::Declarations;
use binding::share_tables::LogShareTable;
use product_gym::ids::AccountId;
use product_gym::reads::history::PageLimit;
use product_gym::share::LogShare;
use product_gym::time::EpochMillis;
use sync_server::errors::StoreFault;
use sync_server::ports::clock::Clock;
use sync_server::ports::store::Store;

// The links that open an account's log now, newest first.
pub struct ListLogSharesAction<S, G> {
    store: Arc<S>,
    log_shares: G,
    clock: Arc<dyn Clock>,
}

impl<S: Store, G: LogShareTable<S::Read>> ListLogSharesAction<S, G> {
    pub fn new(store: Arc<S>, log_shares: G, clock: Arc<dyn Clock>) -> Self {
        Self {
            store,
            log_shares,
            clock,
        }
    }

    pub async fn run(
        &self,
        account: &AccountId,
        limit: PageLimit,
        offset: u32,
    ) -> Result<Vec<LogShare>, StoreFault> {
        let account = Declarations::engine_account(account)?;
        let now = EpochMillis::new(self.clock.now().get());

        let mut read = self.store.read().await?;
        self.log_shares.find_live(&mut read, &account, now, limit, offset).await
    }
}

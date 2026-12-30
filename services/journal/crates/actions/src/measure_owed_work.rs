use std::collections::HashMap;
use std::sync::Arc;

use echoes::owed_work::OwedWork;
use echoes::ports::{EchoAccountRepository, EchoPageRepository};
use product_journal::clock::EpochMillis;
use sync_server::errors::StoreFault;
use sync_server::ports::clock::Clock;
use sync_server::ports::store::Store;

use crate::errors::ActionFailure;

// Measures what is owed now, so that work nobody does is noticed.
pub struct MeasureOwedWork<S, T> {
    store: Arc<S>,
    tables: T,
    clock: Arc<dyn Clock>,
}

impl<S, T> MeasureOwedWork<S, T>
where
    S: Store,
    T: EchoAccountRepository<S::Read, Fault = StoreFault>
        + EchoPageRepository<S::Read, Fault = StoreFault>,
{
    pub fn new(store: Arc<S>, tables: T, clock: Arc<dyn Clock>) -> MeasureOwedWork<S, T> {
        MeasureOwedWork {
            store,
            tables,
            clock,
        }
    }

    pub async fn run(&self) -> Result<OwedWork, ActionFailure> {
        let now = EpochMillis::new(self.clock.now().get());
        let mut read = self.store.read().await?;
        let backlogs = self.tables.find_backlogs(&mut read, now).await?;
        let paid_at = self.tables.find_paid_at(&mut read).await?;

        let mut accounts = HashMap::new();
        for backlog in &backlogs {
            let account = self.tables.find_account(&mut read, backlog.account()).await?;
            accounts.extend(account.map(|account| (account.account().clone(), account)));
        }

        Ok(OwedWork::new(&backlogs, &accounts, paid_at, now))
    }
}

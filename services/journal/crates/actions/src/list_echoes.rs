use std::collections::BTreeSet;
use std::ops::RangeInclusive;
use std::sync::Arc;

use binding::stored_pages::StoredPages;
use echoes::ids::AccountId;
use echoes::ports::{DismissalRepository, EchoPageRepository, EchoRepository};
use echoes::standing::{EchoList, StandingEcho};
use pages::day::Day;
use sync_server::errors::StoreFault;
use sync_server::ports::store::Store;

use crate::errors::ActionFailure;

// Lists the echoes of the pages of some days as their reader is shown them.
pub struct ListEchoes<S, T> {
    store: Arc<S>,
    stored_pages: Arc<StoredPages>,
    tables: T,
}

impl<S, T> ListEchoes<S, T>
where
    S: Store,
    T: EchoRepository<S::Read, Fault = StoreFault>
        + DismissalRepository<S::Read, Fault = StoreFault>
        + EchoPageRepository<S::Read, Fault = StoreFault>,
{
    pub fn new(store: Arc<S>, stored_pages: Arc<StoredPages>, tables: T) -> ListEchoes<S, T> {
        ListEchoes {
            store,
            stored_pages,
            tables,
        }
    }

    pub async fn run(
        &self,
        account: &AccountId,
        days: RangeInclusive<Day>,
    ) -> Result<EchoList, ActionFailure> {
        let mut read = self.store.read().await?;
        let standing = self.tables.find_echoes(&mut read, account, days).await?;
        let written_count = self.tables.count_written(&mut read, account).await?;

        let triggers: Vec<_> = standing.iter().map(|echo| echo.texts().trigger()).collect();
        let dismissals = self.tables.find_dismissals(&mut read, account, &triggers).await?;

        let match_days: BTreeSet<Day> = standing.iter().map(StandingEcho::match_day).collect();
        let match_days: Vec<Day> = match_days.into_iter().collect();
        let older_pages = self.stored_pages.find_documents(&mut read, account, &match_days).await?;

        Ok(EchoList::new(
            standing,
            &dismissals,
            &older_pages,
            written_count,
        ))
    }
}

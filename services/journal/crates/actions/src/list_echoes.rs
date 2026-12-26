use std::ops::RangeInclusive;
use std::sync::Arc;

use binding::stored_pages::StoredPages;
use echoes::ids::AccountId;
use echoes::ports::{DismissalRepository, EchoPageRepository, EchoRepository};
use echoes::standing::{EchoList, UnplacedEchoes};
use product_journal::day::Day;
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
    // Pages in memory at once: each is read whole, up to 1 MiB, for the few words of it that are quoted.
    pub const PAGES_AT_ONCE: usize = 4;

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
        let most = EchoList::MOST_ECHOES;
        let standing = self.tables.find_echoes(&mut read, account, days, most).await?;
        let written_count = self.tables.count_written(&mut read, account).await?;

        let triggers: Vec<_> = standing.iter().map(|echo| echo.texts().trigger()).collect();
        let dismissals = self.tables.find_dismissals(&mut read, account, &triggers).await?;

        let mut unplaced = UnplacedEchoes::new(standing, &dismissals);
        let mut listed = Vec::new();
        for days in unplaced.match_days().chunks(Self::PAGES_AT_ONCE) {
            let older_pages = self.stored_pages.find_documents(&mut read, account, days).await?;
            listed.extend(unplaced.place(&older_pages));
        }

        Ok(EchoList::new(listed, written_count))
    }
}

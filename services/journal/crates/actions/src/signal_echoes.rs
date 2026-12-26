use std::sync::Arc;

use binding::stored_pages::StoredPages;
use echoes::batch::EchoBatch;
use echoes::ids::AccountId;
use echoes::ports::{BatchWriter, EchoRepository};
use echoes::signals::{EchoSignal, Reaction};
use echoes::standing::EchoList;
use product_journal::day::Day;
use sync_server::errors::StoreFault;
use sync_server::ports::store::{ReadTransaction, Store};

use crate::errors::{ActionFailure, CommitFailure};
use crate::transactions::commit_batch;

// Keeps what the reader did with a page's echoes: with those of one older day, or with all of them. Told twice it is kept once.
pub struct SignalEchoes<S, T> {
    store: Arc<S>,
    tables: T,
}

impl<S, T> SignalEchoes<S, T>
where
    S: Store,
    T: EchoRepository<S::Read, Fault = StoreFault>
        + BatchWriter<S::ProductStorage, Fault = StoreFault>,
{
    pub fn new(store: Arc<S>, tables: T) -> SignalEchoes<S, T> {
        SignalEchoes { store, tables }
    }

    pub async fn run(
        &self,
        account: &AccountId,
        day: Day,
        match_day: Option<Day>,
        reaction: Reaction,
    ) -> Result<(), ActionFailure> {
        let mut read = self.store.read().await?;
        let epoch = read.find_epoch().await?;
        let most = EchoList::MOST_ECHOES;
        let echoes = self.tables.find_echoes(&mut read, account, day..=day, most).await?;
        drop(read);

        let mut batch = EchoBatch::new();
        let meant = echoes
            .into_iter()
            .filter(|echo| match_day.is_none_or(|match_day| echo.match_day() == match_day));
        for echo in meant {
            batch.add_signal(account, EchoSignal::new(echo, reaction));
        }

        let write = self.store.write(&StoredPages::account(account)?, &epoch).await;
        match commit_batch(&self.tables, write, &batch).await {
            // One to an echo that went meanwhile is left out, and an erased account has none.
            Ok(()) | Err(CommitFailure::Erased) => Ok(()),
            Err(CommitFailure::Moved(moved)) => {
                unreachable!("a reaction saves no versioned row: {moved}")
            }
            Err(CommitFailure::Fenced) => Err(ActionFailure::Fenced),
            Err(CommitFailure::Store(fault)) => Err(fault.into()),
        }
    }
}

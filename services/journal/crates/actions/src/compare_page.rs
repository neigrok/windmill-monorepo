use std::collections::HashSet;
use std::panic::resume_unwind;
use std::sync::Arc;

use echoes::ids::AccountId;
use echoes::passages::Identity;
use echoes::ports::{DismissalRepository, PassageRepository};
use echoes::retrieval::EmbeddedPassage;
use echoes::rules::SelectionRules;
use echoes::selection::{Dismissal, PageSelection};
use echoes::versions::EmbedVersion;
use product_journal::day::Day;
use sync_server::errors::StoreFault;
use sync_server::ports::store::Store;
use tokio::sync::{Mutex, OwnedMutexGuard};
use tokio::task::spawn_blocking;

use crate::errors::ActionFailure;

// Compares a page with the account's newest passages. They fill tens of megabytes, so one page is compared at a time, whoever asks.
pub struct ComparePage<S, T> {
    store: Arc<S>,
    tables: T,
    turn: Arc<Mutex<()>>,
}

impl<S, T> ComparePage<S, T>
where
    S: Store,
    T: PassageRepository<S::Read, Fault = StoreFault>
        + DismissalRepository<S::Read, Fault = StoreFault>,
{
    pub fn new(store: Arc<S>, tables: T) -> ComparePage<S, T> {
        ComparePage {
            store,
            tables,
            turn: Arc::new(Mutex::new(())),
        }
    }

    // `nearest` also tells of that many of the closest passages that were not retrieved.
    pub async fn run(
        &self,
        account: &AccountId,
        day: Day,
        embed: &EmbedVersion,
        nearest: usize,
    ) -> Result<ComparedPage, ActionFailure> {
        let turn = Arc::clone(&self.turn).lock_owned().await;

        let mut read = self.store.read().await?;
        let own = self.tables.find_passages(&mut read, account, day).await?;
        let own: Vec<EmbeddedPassage> =
            own.into_iter().map(|passage| passage.into_embedded(day)).collect();
        let most = SelectionRules::MOST_COMPARED;
        let newest = self.tables.find_newest(&mut read, account, embed, most).await?;
        let hashes: Vec<_> =
            own.iter().map(|passage| Identity::new(passage.text()).hash()).collect();
        let dismissals = self.tables.find_dismissals(&mut read, account, &hashes).await?;
        drop(read);

        // It takes long enough for a request to notice, so none waits on the thread that chooses.
        let choosing =
            spawn_blocking(move || ComparedPage::new(own, newest, &dismissals, nearest, turn));
        match choosing.await {
            Ok(compared) => Ok(compared),
            Err(ended) => resume_unwind(ended.into_panic()),
        }
    }
}

// A page's passages beside those it was compared with, and what was chosen among them. The next page waits until it is let go.
pub struct ComparedPage {
    own: Vec<EmbeddedPassage>,
    newest: Vec<EmbeddedPassage>,
    selection: PageSelection,
    _turn: OwnedMutexGuard<()>,
}

impl ComparedPage {
    pub fn new(
        own: Vec<EmbeddedPassage>,
        newest: Vec<EmbeddedPassage>,
        dismissals: &HashSet<Dismissal>,
        nearest: usize,
        turn: OwnedMutexGuard<()>,
    ) -> ComparedPage {
        let rules = &SelectionRules::SHIPPED;
        let selection = PageSelection::new(&own, &newest, dismissals, rules, nearest);

        ComparedPage {
            own,
            newest,
            selection,
            _turn: turn,
        }
    }

    pub fn own(&self) -> &[EmbeddedPassage] {
        &self.own
    }

    // The account's newest passages, the page's own among them.
    pub fn newest(&self) -> &[EmbeddedPassage] {
        &self.newest
    }

    pub fn selection(&self) -> &PageSelection {
        &self.selection
    }

    // What was chosen, once the passages are let go.
    pub fn into_selection(self) -> PageSelection {
        self.selection
    }
}

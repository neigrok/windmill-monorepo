use std::collections::HashSet;
use std::sync::Arc;

use echoes::echo_page::EchoPage;
use echoes::ids::AccountId;
use echoes::ports::{DismissalRepository, EchoPageRepository, EchoRepository, PassageRepository};
use echoes::selection::Dismissal;
use echoes::standing::{EchoList, StandingEcho};
use product_journal::day::Day;
use sync_server::errors::StoreFault;
use sync_server::ports::store::Store;

use crate::compare_page::{ComparePage, ComparedPage};
use crate::errors::ActionFailure;

// Tells why a page has the echoes it has, by choosing again among the passages stored now. It calls no model and writes nothing.
pub struct ExplainPage<S, T> {
    store: Arc<S>,
    tables: T,
    compare: Arc<ComparePage<S, T>>,
}

impl<S, T> ExplainPage<S, T>
where
    S: Store,
    T: EchoPageRepository<S::Read, Fault = StoreFault>
        + EchoRepository<S::Read, Fault = StoreFault>
        + PassageRepository<S::Read, Fault = StoreFault>
        + DismissalRepository<S::Read, Fault = StoreFault>,
{
    // For each passage of the page, how many of the closest passages that were not retrieved are told as well.
    pub const NEAREST: usize = 10;

    pub fn new(store: Arc<S>, tables: T, compare: Arc<ComparePage<S, T>>) -> ExplainPage<S, T> {
        ExplainPage {
            store,
            tables,
            compare,
        }
    }

    // None where Echoes knows no page of that day.
    pub async fn run(
        &self,
        account: &AccountId,
        day: Day,
    ) -> Result<Option<ExplainedPage>, ActionFailure> {
        let mut read = self.store.read().await?;
        let Some(page) = self.tables.find_page(&mut read, account, day).await? else {
            return Ok(None);
        };
        let most = EchoList::MOST_ECHOES;
        let echoes = self.tables.find_echoes(&mut read, account, day..=day, most).await?;
        let triggers: Vec<_> = echoes.iter().map(|echo| echo.texts().trigger()).collect();
        let dismissals = self.tables.find_dismissals(&mut read, account, &triggers).await?;
        drop(read);

        // One that was never cut has no passages to compare.
        let compared = match page.cut() {
            Some(cut) => {
                let compared = self.compare.run(account, day, cut.embed(), Self::NEAREST);
                Some(compared.await?)
            }
            None => None,
        };

        Ok(Some(ExplainedPage {
            page,
            compared,
            echoes,
            dismissals,
        }))
    }
}

// What is owed for a page, what is chosen for it now, and the echoes it has.
pub struct ExplainedPage {
    page: EchoPage,
    compared: Option<ComparedPage>,
    echoes: Vec<StandingEcho>,
    dismissals: HashSet<Dismissal>,
}

impl ExplainedPage {
    pub fn page(&self) -> &EchoPage {
        &self.page
    }

    pub fn compared(&self) -> Option<&ComparedPage> {
        self.compared.as_ref()
    }

    pub fn echoes(&self) -> &[StandingEcho] {
        &self.echoes
    }

    pub fn is_dismissed(&self, echo: &StandingEcho) -> bool {
        self.dismissals.contains(&echo.texts())
    }
}

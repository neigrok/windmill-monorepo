use std::sync::Arc;

use binding::stored_pages::StoredPages;
use echoes::derivation::Claim;
use echoes::passages::Identity;
use echoes::ports::{
    BatchWriter, Curator, DismissalRepository, EchoAccountRepository, EchoPageRepository,
    PassSigner, PassageRepository, Segmenter,
};
use echoes::retrieval::EmbeddedPassage;
use echoes::rules::SelectionRules;
use echoes::selection::PageSelection;
use echoes::verdicts::{Curation, CuratorQuestion};
use echoes::versions::PipelineVersions;
use pages::clock::EpochMillis;
use sync_server::errors::StoreFault;
use sync_server::ports::clock::{Clock, Entropy};
use sync_server::ports::store::{ReadTransaction, Store};

use crate::calls::SignedCalls;
use crate::errors::{ActionFailure, CommitFailure, Stop};
use crate::transactions::commit_batch;

// Chooses the passages a claimed page may echo, asks the curator of them, and stores what it keeps.
pub struct JudgePage<S, T, M> {
    store: Arc<S>,
    tables: T,
    calls: SignedCalls<M>,
    clock: Arc<dyn Clock>,
}

impl<S, T, M> JudgePage<S, T, M>
where
    S: Store,
    T: EchoAccountRepository<S::Read, Fault = StoreFault>
        + EchoPageRepository<S::Read, Fault = StoreFault>
        + PassageRepository<S::Read, Fault = StoreFault>
        + DismissalRepository<S::Read, Fault = StoreFault>
        + BatchWriter<S::ProductStorage, Fault = StoreFault>,
    M: PassSigner + Segmenter + Curator,
{
    pub const ATTEMPTS: usize = 3;

    pub fn new(
        store: Arc<S>,
        tables: T,
        models: Arc<M>,
        clock: Arc<dyn Clock>,
        entropy: Arc<dyn Entropy>,
    ) -> JudgePage<S, T, M> {
        JudgePage {
            store,
            tables,
            calls: SignedCalls::new(models, entropy),
            clock,
        }
    }

    pub async fn run(&self, claim: &Claim, versions: &PipelineVersions) -> Result<(), Stop> {
        let curation = self.curate(claim, versions).await?;

        let account = claim.account().account();
        for _ in 0..Self::ATTEMPTS {
            let mut read = self.store.read().await?;
            let epoch = read.find_epoch().await?;
            let day = claim.page().day();
            let held = self.tables.find_account(&mut read, account).await?.ok_or(Stop::Lost)?;
            let page = self.tables.find_page(&mut read, account, day).await?.ok_or(Stop::Lost)?;
            drop(read);

            let now = EpochMillis::new(self.clock.now().get());
            let claim = claim.clone().reloaded(held, page);
            let batch = claim.judge(curation.clone(), versions, now)?;

            let write = self.store.write(&StoredPages::account(account)?, &epoch).await;
            match commit_batch(&self.tables, write, &batch).await {
                Ok(()) => return Ok(()),
                Err(CommitFailure::Moved(_)) => {}
                Err(CommitFailure::Fenced | CommitFailure::Erased) => return Err(Stop::Lost),
                Err(CommitFailure::Store(fault)) => return Err(fault.into()),
            }
        }

        Err(Stop::Failed(ActionFailure::Contended {
            attempts: Self::ATTEMPTS,
        }))
    }

    // What the curator makes of the page's best pairs. Where there is none, nobody is asked.
    async fn curate(&self, claim: &Claim, versions: &PipelineVersions) -> Result<Curation, Stop> {
        let account = claim.account().account();
        let day = claim.page().day();
        let mut read = self.store.read().await?;
        let own = self.tables.find_passages(&mut read, account, day).await?;
        let own: Vec<EmbeddedPassage> =
            own.into_iter().map(|passage| passage.into_embedded(day)).collect();
        let most = SelectionRules::MOST_COMPARED;
        let newest = self.tables.find_newest(&mut read, account, versions.embed(), most).await?;
        let hashes: Vec<_> =
            own.iter().map(|passage| Identity::new(passage.text()).hash()).collect();
        let dismissals = self.tables.find_dismissals(&mut read, account, &hashes).await?;
        drop(read);

        let selection = PageSelection::new(&own, &newest, &dismissals, &SelectionRules::SHIPPED, 0);
        let question = CuratorQuestion::new(&own, &newest, selection.pairings());
        let verdicts = match &question {
            Some(question) => self.calls.judge(account, question).await?,
            None => vec![],
        };

        Ok(Curation::new(&selection, question.as_ref(), &verdicts))
    }
}

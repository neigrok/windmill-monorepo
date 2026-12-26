use std::sync::Arc;

use binding::stored_pages::StoredPages;
use echoes::derivation::Claim;
use echoes::ports::{
    BatchWriter, Curator, DismissalRepository, EchoAccountRepository, EchoPageRepository,
    PassSigner, PassageRepository,
};
use echoes::verdicts::{Curation, CuratorQuestion};
use echoes::versions::PipelineVersions;
use product_journal::clock::EpochMillis;
use sync_server::errors::StoreFault;
use sync_server::ports::clock::Clock;
use sync_server::ports::store::{ReadTransaction, Store};

use crate::calls::SignedCalls;
use crate::compare_page::ComparePage;
use crate::errors::{ActionFailure, CommitFailure, Stop};
use crate::transactions::commit_batch;

// How many pairs were put to the curator, and how many of them are echoes now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Judged {
    pub proposed_count: usize,
    pub kept_count: usize,
}

// Chooses the passages a claimed page may echo, asks the curator of them, and stores what it keeps.
pub struct JudgePage<S, T, P, A> {
    store: Arc<S>,
    tables: T,
    compare: Arc<ComparePage<S, T>>,
    calls: Arc<SignedCalls<P, A>>,
    clock: Arc<dyn Clock>,
}

impl<S, T, P, A> JudgePage<S, T, P, A>
where
    S: Store,
    T: EchoAccountRepository<S::Read, Fault = StoreFault>
        + EchoPageRepository<S::Read, Fault = StoreFault>
        + PassageRepository<S::Read, Fault = StoreFault>
        + DismissalRepository<S::Read, Fault = StoreFault>
        + BatchWriter<S::ProductStorage, Fault = StoreFault>,
    P: PassSigner,
    A: Curator,
{
    pub const ATTEMPTS: usize = 3;

    pub fn new(
        store: Arc<S>,
        tables: T,
        compare: Arc<ComparePage<S, T>>,
        calls: Arc<SignedCalls<P, A>>,
        clock: Arc<dyn Clock>,
    ) -> JudgePage<S, T, P, A> {
        JudgePage {
            store,
            tables,
            compare,
            calls,
            clock,
        }
    }

    // `is_cut_paid` is whether this claim has paid for the page's cut.
    pub async fn run(
        &self,
        claim: &Claim,
        is_cut_paid: bool,
        versions: &PipelineVersions,
    ) -> Result<Judged, Stop> {
        let (proposed_count, curation) = self.curate(claim, versions).await?;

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
            let batch = claim.judge(curation.clone(), is_cut_paid, versions, now)?;

            let write = self.store.write(&StoredPages::account(account)?, &epoch).await;
            match commit_batch(&self.tables, write, &batch).await {
                Ok(()) => {
                    return Ok(Judged {
                        proposed_count,
                        kept_count: curation.kept().len(),
                    });
                }
                Err(CommitFailure::Moved(_)) => {}
                Err(CommitFailure::Fenced | CommitFailure::Erased) => return Err(Stop::Lost),
                Err(CommitFailure::Store(fault)) => return Err(fault.into()),
            }
        }

        Err(Stop::Failed(ActionFailure::Contended {
            attempts: Self::ATTEMPTS,
        }))
    }

    // How many pairs were proposed, and what the curator makes of them. Where there is none, nobody is asked.
    async fn curate(
        &self,
        claim: &Claim,
        versions: &PipelineVersions,
    ) -> Result<(usize, Curation), Stop> {
        let account = claim.account().account();
        let day = claim.page().day();
        let compared = self.compare.run(account, day, versions.embed(), 0).await?;
        let pairings = compared.selection().pairings();
        let question = CuratorQuestion::new(compared.own(), compared.newest(), pairings);

        // The answer may take minutes, and the passages are not held for it.
        let selection = compared.into_selection();
        let verdicts = match &question {
            Some(question) => self.calls.ask(account, question).await?,
            None => vec![],
        };

        let curation = Curation::new(&selection, question.as_ref(), &verdicts);
        Ok((selection.pairings().len(), curation))
    }
}

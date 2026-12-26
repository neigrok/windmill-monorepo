use std::sync::Arc;

use binding::stored_pages::StoredPages;
use echoes::answers::Refusal;
use echoes::derivation::Claim;
use echoes::page_cut::PageCut;
use echoes::passages::Atoms;
use echoes::ports::{
    BatchWriter, EchoAccountRepository, EchoPageRepository, EchoRepository, Embedder, PassSigner,
    PassageRepository, Segmenter,
};
use echoes::reconcile::ReconciledPassages;
use echoes::versions::PipelineVersions;
use product_journal::clock::EpochMillis;
use sync_server::errors::StoreFault;
use sync_server::ports::clock::Clock;
use sync_server::ports::store::{ReadTransaction, Store};

use crate::calls::SignedCalls;
use crate::errors::{ActionFailure, CommitFailure, Stop};
use crate::transactions::commit_batch;

// Cuts a claimed page into passages, places the new ones and stores them. A judgement that fails later finds the cut and buys no other.
pub struct CutPage<S, T, P, A, E> {
    store: Arc<S>,
    stored_pages: Arc<StoredPages>,
    tables: T,
    calls: Arc<SignedCalls<P, A>>,
    embedder: Arc<E>,
    clock: Arc<dyn Clock>,
}

impl<S, T, P, A, E> CutPage<S, T, P, A, E>
where
    S: Store,
    T: EchoAccountRepository<S::Read, Fault = StoreFault>
        + EchoPageRepository<S::Read, Fault = StoreFault>
        + PassageRepository<S::Read, Fault = StoreFault>
        + EchoRepository<S::Read, Fault = StoreFault>
        + BatchWriter<S::ProductStorage, Fault = StoreFault>,
    P: PassSigner,
    A: Segmenter,
    E: Embedder,
{
    pub const ATTEMPTS: usize = 3;

    pub fn new(
        store: Arc<S>,
        stored_pages: Arc<StoredPages>,
        tables: T,
        calls: Arc<SignedCalls<P, A>>,
        embedder: Arc<E>,
        clock: Arc<dyn Clock>,
    ) -> CutPage<S, T, P, A, E> {
        CutPage {
            store,
            stored_pages,
            tables,
            calls,
            embedder,
            clock,
        }
    }

    // What the page was cut into.
    pub async fn run(&self, claim: &Claim, versions: &PipelineVersions) -> Result<PageCut, Stop> {
        let cut = self.find_cut(claim, versions).await?;

        let account = claim.account().account();
        let day = claim.page().day();
        for _ in 0..Self::ATTEMPTS {
            let mut read = self.store.read().await?;
            let epoch = read.find_epoch().await?;
            let held = self.tables.find_account(&mut read, account).await?.ok_or(Stop::Lost)?;
            let page = self.tables.find_page(&mut read, account, day).await?.ok_or(Stop::Lost)?;
            let stored = self.tables.find_passages(&mut read, account, day).await?;
            let most = Claim::MOST_POINTING;
            let days = self.tables.find_days_pointing_at(&mut read, account, day, most).await?;
            let pointing = self.tables.find_pages(&mut read, account, &days).await?;
            drop(read);

            let fresh = cut.passages().to_vec();
            let reconciled = ReconciledPassages::new(&stored, fresh, versions.embed());
            let unplaced = reconciled.unplaced();
            let embeddings = if unplaced.is_empty() {
                vec![]
            } else {
                self.embedder.embed(versions.embed(), &unplaced).await?
            };
            let placed = reconciled.place(embeddings).map_err(|_| Refusal::EmbedderFailed)?;

            let now = EpochMillis::new(self.clock.now().get());
            let claim = claim.clone().reloaded(held, page);
            let batch = claim.cut(&cut, placed, pointing, versions, now)?;

            let write = self.store.write(&StoredPages::account(account)?, &epoch).await;
            match commit_batch(&self.tables, write, &batch).await {
                Ok(()) => return Ok(cut),
                // A delete may have taken the passages this cut was reconciled with, so it is reconciled again.
                Err(CommitFailure::Moved(_)) => {}
                Err(CommitFailure::Fenced | CommitFailure::Erased) => return Err(Stop::Lost),
                Err(CommitFailure::Store(fault)) => return Err(fault.into()),
            }
        }

        Err(Stop::Failed(ActionFailure::Contended {
            attempts: Self::ATTEMPTS,
        }))
    }

    // The cut the page has already or could have no other way, or else the segmenter's.
    async fn find_cut(&self, claim: &Claim, versions: &PipelineVersions) -> Result<PageCut, Stop> {
        let account = claim.account().account();
        let day = claim.page().day();
        let mut read = self.store.read().await?;
        let page = self.tables.find_page(&mut read, account, day).await?.ok_or(Stop::Lost)?;
        let mut documents = self.stored_pages.find_documents(&mut read, account, &[day]).await?;
        let document = documents.remove(&day).ok_or(Stop::Lost)?;
        let stored = self.tables.find_passages(&mut read, account, day).await?;
        drop(read);

        let atoms = Atoms::new(document.body());
        if let Some(cut) = PageCut::free(&page, &atoms, &stored, versions.segment()) {
            return Ok(cut);
        }

        let starts = self.calls.ask(account, &atoms).await?;
        Ok(PageCut::paid(&atoms, &starts).map_err(|_| Refusal::Unusable)?)
    }
}

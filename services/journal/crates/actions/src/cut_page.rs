use std::sync::Arc;

use binding::stored_pages::StoredPages;
use echoes::answers::Refusal;
use echoes::derivation::Claim;
use echoes::echo_page::BodyHash;
use echoes::passages::{Atoms, Passage};
use echoes::ports::{
    BatchWriter, Curator, EchoAccountRepository, EchoPageRepository, EchoRepository, Embedder,
    PassSigner, PassageRepository, Segmenter,
};
use echoes::reconcile::ReconciledPassages;
use echoes::versions::PipelineVersions;
use pages::clock::EpochMillis;
use sync_server::errors::StoreFault;
use sync_server::ports::clock::{Clock, Entropy};
use sync_server::ports::store::{ReadTransaction, Store};

use crate::calls::SignedCalls;
use crate::errors::{ActionFailure, CommitFailure, Stop};
use crate::transactions::commit_batch;

// Cuts a claimed page into passages, places the new ones and stores them. A judgement that fails later finds the cut and buys no other.
pub struct CutPage<S, T, M> {
    store: Arc<S>,
    stored_pages: Arc<StoredPages>,
    tables: T,
    models: Arc<M>,
    calls: SignedCalls<M>,
    clock: Arc<dyn Clock>,
}

impl<S, T, M> CutPage<S, T, M>
where
    S: Store,
    T: EchoAccountRepository<S::Read, Fault = StoreFault>
        + EchoPageRepository<S::Read, Fault = StoreFault>
        + PassageRepository<S::Read, Fault = StoreFault>
        + EchoRepository<S::Read, Fault = StoreFault>
        + BatchWriter<S::ProductStorage, Fault = StoreFault>,
    M: PassSigner + Segmenter + Curator + Embedder,
{
    pub const ATTEMPTS: usize = 3;

    pub fn new(
        store: Arc<S>,
        stored_pages: Arc<StoredPages>,
        tables: T,
        models: Arc<M>,
        clock: Arc<dyn Clock>,
        entropy: Arc<dyn Entropy>,
    ) -> CutPage<S, T, M> {
        CutPage {
            store,
            stored_pages,
            tables,
            calls: SignedCalls::new(Arc::clone(&models), entropy),
            models,
            clock,
        }
    }

    pub async fn run(&self, claim: &Claim, versions: &PipelineVersions) -> Result<(), Stop> {
        let (body, passages) = self.find_passages(claim, versions).await?;

        let account = claim.account().account();
        let day = claim.page().day();
        for _ in 0..Self::ATTEMPTS {
            let mut read = self.store.read().await?;
            let epoch = read.find_epoch().await?;
            let held = self.tables.find_account(&mut read, account).await?.ok_or(Stop::Lost)?;
            let page = self.tables.find_page(&mut read, account, day).await?.ok_or(Stop::Lost)?;
            let stored = self.tables.find_passages(&mut read, account, day).await?;
            let pointing =
                self.tables.find_days_pointing_at(&mut read, account, day, Claim::MOST_POINTING);
            let pointing = pointing.await?;
            let pointing = self.tables.find_pages(&mut read, account, &pointing).await?;
            drop(read);

            let reconciled = ReconciledPassages::new(&stored, passages.clone(), versions.embed());
            let unplaced = reconciled.unplaced();
            let embeddings = if unplaced.is_empty() {
                vec![]
            } else {
                self.models.embed(versions.embed(), &unplaced).await?
            };
            let placed = reconciled.place(embeddings).map_err(|_| Refusal::EmbedderFailed)?;

            let now = EpochMillis::new(self.clock.now().get());
            let claim = claim.clone().reloaded(held, page);
            let batch = claim.cut(body, placed, pointing, versions, now)?;

            let write = self.store.write(&StoredPages::account(account)?, &epoch).await;
            match commit_batch(&self.tables, write, &batch).await {
                Ok(()) => return Ok(()),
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

    // The page's own passages, and the body they are of. The segmenter is asked only where neither the last cut nor the atoms alone tell them.
    async fn find_passages(
        &self,
        claim: &Claim,
        versions: &PipelineVersions,
    ) -> Result<(BodyHash, Vec<Passage>), Stop> {
        let account = claim.account().account();
        let day = claim.page().day();
        let mut read = self.store.read().await?;
        let page = self.tables.find_page(&mut read, account, day).await?.ok_or(Stop::Lost)?;
        let document = self.stored_pages.find_document(&mut read, account, day).await?;
        let document = document.ok_or(Stop::Lost)?;
        let stored = self.tables.find_passages(&mut read, account, day).await?;
        drop(read);

        let body = BodyHash::new(document.body());
        if page.is_segmented(versions.segment()) {
            let passages = stored.iter().map(|stored| stored.passage().clone()).collect();
            return Ok((body, passages));
        }

        let atoms = Atoms::new(document.body());
        if let Some(settled) = atoms.settled() {
            return Ok((body, settled));
        }

        let starts = self.calls.find_starts(account, &atoms.numbered()).await?;
        let units = atoms.units(&starts).map_err(|_| Refusal::Unusable)?;
        Ok((body, units.into_passages()))
    }
}

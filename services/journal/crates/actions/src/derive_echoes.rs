use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use binding::stored_pages::StoredPages;
use echoes::answers::{Refusal, WorkerPause};
use echoes::derivation::Claim;
use echoes::ports::{
    BatchWriter, Curator, DismissalRepository, EchoAccountRepository, EchoPageRepository,
    EchoRepository, Embedder, PassSigner, PassageRepository, Segmenter,
};
use echoes::rules::SelectionRules;
use echoes::versions::PipelineVersions;
use echoes::work::Work;
use pages::clock::EpochMillis;
use sync_server::errors::StoreFault;
use sync_server::ports::clock::{Clock, Entropy};
use sync_server::ports::store::Store;

use crate::claim_derivation::ClaimDerivation;
use crate::cut_page::CutPage;
use crate::errors::{ActionFailure, Stop};
use crate::judge_page::JudgePage;
use crate::refuse_call::RefuseCall;
use crate::release_claims::ReleaseClaims;
use crate::reopen_outdated::ReopenOutdated;

// How one derivation ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DerivationEnd {
    Done,
    Refused(Refusal),
    // Its page was saved or its account erased meanwhile, and nothing of it is stored.
    Lost,
}

// What one pass came to. It names no one's page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Passed {
    Derived { work: Work, end: DerivationEnd },
    // Pages of so many accounts are owed a look under the versions served now.
    Reopened { accounts: usize },
    Idle,
    // An earlier refusal keeps every page waiting until then.
    Paused { until: EpochMillis },
    // Without the embedder's version nothing can be said of what is owed.
    NoEmbedder,
}

impl Passed {
    pub const IDLE_REST: Duration = Duration::from_secs(5);
    pub const EMBEDDER_REST: Duration = Duration::from_secs(60);

    // How long to rest before the next pass.
    pub fn rest(self, now: EpochMillis) -> Duration {
        match self {
            Passed::Derived { .. } | Passed::Reopened { .. } => Duration::ZERO,
            Passed::Idle => Passed::IDLE_REST,
            Passed::Paused { until } => {
                Duration::from_millis(until.millis().saturating_sub(now.millis()))
            }
            Passed::NoEmbedder => Passed::EMBEDDER_REST,
        }
    }
}

// Echoes' worker, a page a pass. A pass may be cut anywhere: the next one, of this process or another, gives its claim back.
pub struct DeriveEchoes<S, T, M> {
    release: ReleaseClaims<S, T>,
    claim: ClaimDerivation<S, T>,
    cut: CutPage<S, T, M>,
    judge: JudgePage<S, T, M>,
    refuse: RefuseCall<S, T>,
    reopen: ReopenOutdated<S, T>,
    models: Arc<M>,
    clock: Arc<dyn Clock>,
    pause: Mutex<WorkerPause>,
}

impl<S, T, M> DeriveEchoes<S, T, M>
where
    S: Store,
    T: Clone
        + EchoAccountRepository<S::Read, Fault = StoreFault>
        + EchoPageRepository<S::Read, Fault = StoreFault>
        + PassageRepository<S::Read, Fault = StoreFault>
        + EchoRepository<S::Read, Fault = StoreFault>
        + DismissalRepository<S::Read, Fault = StoreFault>
        + BatchWriter<S::ProductStorage, Fault = StoreFault>,
    M: PassSigner + Segmenter + Curator + Embedder,
{
    pub fn new(
        store: Arc<S>,
        stored_pages: Arc<StoredPages>,
        tables: T,
        models: Arc<M>,
        clock: Arc<dyn Clock>,
        entropy: Arc<dyn Entropy>,
    ) -> DeriveEchoes<S, T, M> {
        DeriveEchoes {
            release: ReleaseClaims::new(Arc::clone(&store), tables.clone()),
            claim: ClaimDerivation::new(Arc::clone(&store), tables.clone()),
            cut: CutPage::new(
                Arc::clone(&store),
                stored_pages,
                tables.clone(),
                Arc::clone(&models),
                Arc::clone(&clock),
                Arc::clone(&entropy),
            ),
            judge: JudgePage::new(
                Arc::clone(&store),
                tables.clone(),
                Arc::clone(&models),
                Arc::clone(&clock),
                entropy,
            ),
            refuse: RefuseCall::new(Arc::clone(&store), tables.clone()),
            reopen: ReopenOutdated::new(store, tables),
            models,
            clock,
            pause: Mutex::new(WorkerPause::NONE),
        }
    }

    pub async fn run(&self) -> Result<Passed, ActionFailure> {
        let now = self.now();
        self.release.run(now).await?;

        let until = self.pause().until();
        if now < until {
            return Ok(Passed::Paused { until });
        }

        let Ok(embed) = self.models.version().await else {
            return Ok(Passed::NoEmbedder);
        };
        let versions = PipelineVersions::served(embed, &SelectionRules::SHIPPED);

        let Some(claim) = self.claim.run(&versions, now).await? else {
            let accounts = self.reopen.run(&versions, now).await?;
            return Ok(match accounts {
                0 => Passed::Idle,
                accounts => Passed::Reopened { accounts },
            });
        };

        let end = match self.derive(&claim, &versions).await {
            Ok(()) => {
                self.set_pause(WorkerPause::NONE);
                DerivationEnd::Done
            }
            Err(Stop::Refused(refusal)) => {
                let now = self.now();
                self.refuse.run(&claim, refusal, &versions, now).await?;
                self.set_pause(self.pause().after(refusal, now));
                DerivationEnd::Refused(refusal)
            }
            Err(Stop::Lost) => DerivationEnd::Lost,
            Err(Stop::Failed(failure)) => return Err(failure),
        };

        Ok(Passed::Derived {
            work: claim.work(),
            end,
        })
    }

    async fn derive(&self, claim: &Claim, versions: &PipelineVersions) -> Result<(), Stop> {
        if !claim.page().is_cut(versions) {
            self.cut.run(claim, versions).await?;
        }

        match claim.work() {
            Work::Derive => self.judge.run(claim, versions).await,
            Work::CutAlone | Work::PlaceAlone => Ok(()),
        }
    }

    fn now(&self) -> EpochMillis {
        EpochMillis::new(self.clock.now().get())
    }

    fn pause(&self) -> WorkerPause {
        *self.pause.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn set_pause(&self, pause: WorkerPause) {
        *self.pause.lock().unwrap_or_else(PoisonError::into_inner) = pause;
    }
}

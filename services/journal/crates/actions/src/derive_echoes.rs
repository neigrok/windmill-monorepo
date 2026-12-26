use std::sync::Arc;
use std::time::Duration;

use echoes::answers::{Refusal, WorkerPause};
use echoes::derivation::Claim;
use echoes::echo_page::DueCause;
use echoes::page_cut::PageCut;
use echoes::ports::{
    BatchWriter, Curator, DismissalRepository, EchoAccountRepository, EchoPageRepository,
    EchoRepository, Embedder, PassSigner, PassageRepository, Segmenter,
};
use echoes::rules::SelectionRules;
use echoes::versions::{EmbedVersion, PipelineVersions};
use echoes::work::Work;
use product_journal::clock::EpochMillis;
use sync_server::errors::StoreFault;
use sync_server::ports::clock::Clock;
use sync_server::ports::store::Store;
use tokio_util::sync::CancellationToken;

use crate::claim_derivation::ClaimDerivation;
use crate::cut_page::CutPage;
use crate::errors::{ActionFailure, Stop};
use crate::judge_page::{JudgePage, Judged};
use crate::refuse_call::RefuseCall;
use crate::release_claims::ReleaseClaims;
use crate::reopen_outdated::ReopenOutdated;

// How one derivation ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DerivationEnd {
    // It cut the page into so many passages, or into none where the last cut still stood.
    Done { cut_count: usize, judged: Judged },
    Refused(Refusal),
    // Its page was saved, its account erased or its Echoes turned off meanwhile, and nothing of it is stored.
    Lost,
}

// What one pass came to. It names no one's page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Passed {
    Derived {
        cause: DueCause,
        work: Work,
        end: DerivationEnd,
    },
    // Pages of so many accounts are owed a look under the versions served now.
    Reopened {
        accounts: usize,
    },
    Idle,
    // An earlier refusal keeps every page waiting until then.
    Paused {
        until: EpochMillis,
    },
    // Without the embedder's version nothing can be said of what is owed.
    NoEmbedder,
    // It named another version twice in a row. Under a third, all that the last two placed is placed again.
    EmbedderMoving,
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
            Passed::NoEmbedder | Passed::EmbedderMoving => Passed::EMBEDDER_REST,
        }
    }
}

// Echoes' worker, a page a pass. A pass may be cut anywhere: the next one, of this process or another, gives its claim back.
pub struct DeriveEchoes<S, T, P, A, E> {
    release: ReleaseClaims<S, T>,
    claim: ClaimDerivation<S, T>,
    cut: CutPage<S, T, P, A, E>,
    judge: JudgePage<S, T, P, A>,
    refuse: RefuseCall<S, T>,
    reopen: ReopenOutdated<S, T>,
    embedder: Arc<E>,
    clock: Arc<dyn Clock>,
    pause: WorkerPause,
    // What the embedder named itself in the pass before, and whether that was a move.
    embed: Option<EmbedVersion>,
    is_embed_moved: bool,
}

impl<S, T, P, A, E> DeriveEchoes<S, T, P, A, E>
where
    S: Store,
    T: Clone
        + EchoAccountRepository<S::Read, Fault = StoreFault>
        + EchoPageRepository<S::Read, Fault = StoreFault>
        + PassageRepository<S::Read, Fault = StoreFault>
        + EchoRepository<S::Read, Fault = StoreFault>
        + DismissalRepository<S::Read, Fault = StoreFault>
        + BatchWriter<S::ProductStorage, Fault = StoreFault>,
    P: PassSigner,
    A: Segmenter + Curator,
    E: Embedder,
{
    pub fn new(
        store: Arc<S>,
        tables: T,
        cut: CutPage<S, T, P, A, E>,
        judge: JudgePage<S, T, P, A>,
        embedder: Arc<E>,
        clock: Arc<dyn Clock>,
    ) -> DeriveEchoes<S, T, P, A, E> {
        DeriveEchoes {
            release: ReleaseClaims::new(Arc::clone(&store), tables.clone()),
            claim: ClaimDerivation::new(Arc::clone(&store), tables.clone()),
            cut,
            judge,
            refuse: RefuseCall::new(Arc::clone(&store), tables.clone()),
            reopen: ReopenOutdated::new(store, tables),
            embedder,
            clock,
            pause: WorkerPause::NONE,
            embed: None,
            is_embed_moved: false,
        }
    }

    // One pass. Once the service stops it begins no step, so no call is paid for whose answer nobody waits for.
    pub async fn run(&mut self, stop: &CancellationToken) -> Result<Passed, ActionFailure> {
        let now = self.now();
        self.release.run(now).await?;

        let until = self.pause.until();
        if now < until {
            return Ok(Passed::Paused { until });
        }

        let Ok(embed) = self.embedder.version().await else {
            return Ok(Passed::NoEmbedder);
        };
        let was_moved = self.is_embed_moved;
        self.is_embed_moved = self.embed.as_ref().is_some_and(|last| *last != embed);
        self.embed = Some(embed.clone());
        if was_moved && self.is_embed_moved {
            return Ok(Passed::EmbedderMoving);
        }

        let versions = PipelineVersions::served(embed, &SelectionRules::SHIPPED);

        let Some(claim) = self.claim.run(&versions, now).await? else {
            let accounts = self.reopen.run(&versions, now).await?;
            return Ok(match accounts {
                0 => Passed::Idle,
                accounts => Passed::Reopened { accounts },
            });
        };

        let end = match self.derive(&claim, &versions, stop).await {
            Ok((cut, judged)) => {
                let is_cut_paid = cut.as_ref().is_some_and(PageCut::is_paid);
                if is_cut_paid || judged.proposed_count > 0 {
                    self.pause = WorkerPause::NONE;
                }

                let cut_count = cut.map_or(0, |cut| cut.passages().len());
                DerivationEnd::Done { cut_count, judged }
            }
            Err(Stop::Refused(refusal)) => {
                let now = self.now();
                // Before the refusal is stored: a store that takes nothing is no reason to ask again at once.
                self.pause = self.pause.after(refusal, now);
                self.refuse.run(&claim, refusal, &versions, now).await?;
                DerivationEnd::Refused(refusal)
            }
            Err(Stop::Lost) => DerivationEnd::Lost,
            Err(Stop::Failed(failure)) => return Err(failure),
        };

        Ok(Passed::Derived {
            cause: claim.cause(),
            work: claim.work(),
            end,
        })
    }

    // What the page was cut into, where it was not cut already, and what came of its judgement.
    async fn derive(
        &self,
        claim: &Claim,
        versions: &PipelineVersions,
        stop: &CancellationToken,
    ) -> Result<(Option<PageCut>, Judged), Stop> {
        let cut = if claim.page().is_cut(versions) {
            None
        } else if stop.is_cancelled() {
            return Err(Refusal::Stopping.into());
        } else {
            Some(self.cut.run(claim, versions).await?)
        };

        let judged = match claim.work() {
            Work::CutAlone | Work::PlaceAlone => Judged::default(),
            Work::Derive if stop.is_cancelled() => return Err(Refusal::Stopping.into()),
            Work::Derive => {
                let is_cut_paid = cut.as_ref().is_some_and(PageCut::is_paid);
                self.judge.run(claim, is_cut_paid, versions).await?
            }
        };

        Ok((cut, judged))
    }

    fn now(&self) -> EpochMillis {
        EpochMillis::new(self.clock.now().get())
    }
}

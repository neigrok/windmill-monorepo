use std::future::Future;
use std::mem;
use std::time::Duration;

use sync_core::clock::EpochMs;
use sync_core::id::{ReplicaId, ScopeKey};
use sync_core::limits::{SWEEP_FAILURES, SWEEP_TIMEOUT};
use tokio::time;
use tracing::field;

use crate::engine::Engine;
use crate::errors::{AdapterReport, Panic, StoreFault, TransientCause};
use crate::ports::product::Projection;
use crate::ports::store::{Batch, Dated, Removals, RequestKey, Store, WriteTransaction};
use crate::retention::{Horizon, ReplicaRetention, RequestRetention, Retention, ScopeRetention};

// A full batch may leave more; a failed one is undone, unless its COMMIT failed, which only the next pass can tell.
#[derive(Debug, PartialEq)]
pub enum SweptBatch {
    Removed {
        removals: Removals,
        more: bool,
    },
    Elsewhere,
    Failed {
        fault: StoreFault,
        may_have_removed: Option<Removals>,
        more: bool,
    },
}

impl SweptBatch {
    // Whether the next batch has work now; one blocked by another sweeper, or failed before a key, waits for the timer.
    pub fn has_more(&self) -> bool {
        match self {
            Self::Removed { more, .. } | Self::Failed { more, .. } => *more,
            Self::Elsewhere => false,
        }
    }
}

// One turn of the sweep: the batch of each kind that had one to take, by the kind's name.
#[derive(Debug, PartialEq)]
pub struct Swept {
    batches: Vec<(&'static str, SweptBatch)>,
}

impl Swept {
    pub fn new(batches: Vec<(&'static str, SweptBatch)>) -> Self {
        Self { batches }
    }

    pub fn batches(&self) -> &[(&'static str, SweptBatch)] {
        &self.batches
    }

    // Whether the pass's next turn has work now.
    pub fn has_more(&self) -> bool {
        self.batches.iter().any(|(_, batch)| batch.has_more())
    }
}

// One pass past the horizon: each turn removes a batch per kind, oldest first, each in its own transaction.
pub struct Sweep<'a, E, P> {
    engine: &'a E,
    replicas: Pass<ReplicaRetention, ReplicaId>,
    requests: Pass<RequestRetention, RequestKey>,
    scopes: Pass<ScopeRetention<'a, P>, ScopeKey>,
}

impl<'a, S, R, C, I, E, P, Rt> Sweep<'a, Engine<S, R, C, I, E, P, Rt>, P>
where
    S: Store,
    P: Projection<S::ProductStorage>,
{
    pub fn new(engine: &'a Engine<S, R, C, I, E, P, Rt>) -> Self {
        Self {
            engine,
            replicas: Pass::new(ReplicaRetention),
            requests: Pass::new(RequestRetention),
            scopes: Pass::new(ScopeRetention::new(engine.binding().projection())),
        }
    }

    pub async fn run(&mut self, server_now: EpochMs) -> Swept {
        let store = self.engine.store();

        let batches = [
            self.replicas.run(store, server_now).await,
            self.requests.run(store, server_now).await,
            self.scopes.run(store, server_now).await,
        ];
        Swept::new(batches.into_iter().flatten().collect())
    }
}

// A batch goes on after the last keys found, failed or not: restarting would stall on a failure or reread dead entries.
pub struct Pass<K, Key> {
    kind: K,
    found: Vec<Dated<Key>>,
    failures: usize,
    more: bool,
}

impl<K, Key: Clone> Pass<K, Key> {
    pub const ADAPTER: &'static str = "sweep";

    // Twice the server's statement bound, so a slow statement fails there first; only silence or many end here.
    pub const PATIENCE: Duration = SWEEP_TIMEOUT.saturating_mul(2);

    pub fn new(kind: K) -> Self {
        Self {
            kind,
            found: Vec::new(),
            failures: 0,
            more: true,
        }
    }

    // The kind's batch by counts or failure, none once nothing is left; neither stops the next kind's turn.
    pub async fn run<S: Store>(
        &mut self,
        store: &S,
        server_now: EpochMs,
    ) -> Option<(&'static str, SweptBatch)>
    where
        K: Retention<S::Write, Key = Key>,
    {
        if !self.more {
            return None;
        }

        let swept = self.remove_expired(store, server_now).await;
        self.more = swept.has_more();

        match &swept {
            SweptBatch::Removed { removals, more } => {
                tracing::info!(
                    kind = K::NAME,
                    replicas = removals.replicas(),
                    results = removals.results(),
                    requests = removals.requests(),
                    scopes = removals.scopes(),
                    rows = removals.rows(),
                    revisions = removals.revisions(),
                    more,
                    "a sweep removed what is past its horizon"
                );
            }
            SweptBatch::Elsewhere => {
                tracing::info!(
                    kind = K::NAME,
                    "a sweep did nothing: another holds its place"
                );
            }
            SweptBatch::Failed {
                fault,
                may_have_removed,
                more,
            } => {
                let first_since = self.found.first().map(|dated| dated.since().get());
                let last_since = self.found.last().map(|dated| dated.since().get());
                let may_have_removed = may_have_removed.map(field::display);
                match fault {
                    StoreFault::Transient(_) => tracing::warn!(
                        kind = K::NAME,
                        first_since,
                        last_since,
                        may_have_removed,
                        more,
                        %fault,
                        "a sweep's batch failed"
                    ),
                    StoreFault::Fault(_) => tracing::error!(
                        kind = K::NAME,
                        first_since,
                        last_since,
                        may_have_removed,
                        more,
                        %fault,
                        "a sweep's batch failed"
                    ),
                }
            }
        }
        Some((K::NAME, swept))
    }

    // Its end awaited, so the next finds the place free; failed keys are passed until `SWEEP_FAILURES` blame the store.
    pub async fn remove_expired<S: Store>(&mut self, store: &S, server_now: EpochMs) -> SweptBatch
    where
        K: Retention<S::Write, Key = Key>,
    {
        let after = mem::take(&mut self.found).pop();
        let Some(horizon) = Horizon::new(server_now, K::KEPT) else {
            return SweptBatch::Removed {
                removals: Removals::default(),
                more: false,
            };
        };

        let mut transaction = match Self::ended(store.maintain()).await {
            Ok(transaction) => transaction,
            Err(fault) => {
                return SweptBatch::Failed {
                    fault,
                    may_have_removed: None,
                    more: false,
                };
            }
        };
        let written = self.write_removals(after.as_ref(), horizon, &mut transaction);
        let written = Self::ended(written).await;
        let ended = match &written {
            Ok(Some(_)) => Self::ended(transaction.commit(Batch::new())).await,
            Ok(None) | Err(_) => Self::ended(transaction.rollback()).await,
        };

        let is_full = self.found.len() == K::BATCH;
        let (fault, may_have_removed) = match (written, ended) {
            (Ok(Some(removals)), Ok(())) => {
                return SweptBatch::Removed {
                    removals,
                    more: is_full,
                };
            }
            (Ok(None), Ok(())) => return SweptBatch::Elsewhere,
            (Ok(removals), Err(fault)) => (fault, removals),
            (Err(fault), Ok(())) => (fault, None),
            (Err(fault), Err(rollback)) => {
                tracing::warn!(
                    kind = K::NAME,
                    fault = %rollback,
                    "a failed sweep's rollback failed too"
                );
                (fault, None)
            }
        };

        self.failures += 1;
        SweptBatch::Failed {
            fault,
            may_have_removed,
            more: is_full && self.failures < SWEEP_FAILURES,
        }
    }

    // The one way an entry goes: claim the place, find keys, lock and reread them, remove those still past the horizon.
    pub async fn write_removals<W: WriteTransaction>(
        &mut self,
        after: Option<&Dated<Key>>,
        horizon: Horizon,
        transaction: &mut W,
    ) -> Result<Option<Removals>, StoreFault>
    where
        K: Retention<W, Key = Key>,
    {
        if !transaction.claim_sweep().await? {
            return Ok(None);
        }

        self.found = self.kind.find(after, horizon.at(), K::BATCH, transaction).await?;
        let keys: Vec<Key> = self.found.iter().map(|dated| dated.key().clone()).collect();

        let entries = self.kind.lock(&keys, transaction).await?;
        let expired = entries.into_iter().filter_map(|entry| {
            let kept_since = self.kind.kept_since(&entry);
            horizon.expired(entry, kept_since)
        });

        let mut batch = Batch::new();
        self.kind.remove(expired.collect(), &mut batch, transaction).await?;
        let removals = transaction.count_removals(&batch).await?;
        transaction.apply(batch).await?;
        Ok(Some(removals))
    }

    // A step of a batch by its end, a panic, as in a product's hook, and a silence among them.
    pub async fn ended<T>(
        step: impl Future<Output = Result<T, StoreFault>>,
    ) -> Result<T, StoreFault> {
        let ended = time::timeout(Self::PATIENCE, Panic::catch(step)).await;
        ended.unwrap_or_else(|_| {
            let detail = format!("no end within {:?}", Self::PATIENCE);
            let report = AdapterReport::new(Self::ADAPTER, &detail);
            Err(StoreFault::Transient(TransientCause::Connection(report)))
        })
    }
}

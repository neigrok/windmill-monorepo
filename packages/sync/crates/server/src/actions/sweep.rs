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

// What a batch of one kind came to. A full batch may leave more behind it. One that failed is undone, unless
// it was its COMMIT that failed: then it may stand whole, and only the next pass finds out.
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
    // Whether the kind's next batch has work now. One whose place another sweeper holds, or that failed
    // before it found a key, waits for the service's timer.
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

// engine.md §6.10, G3 to G5: one pass over what is past its horizon. Each turn removes at most a batch of
// each kind, the oldest first, each kind in a transaction of its own, and the next turn goes on from there. A
// new pass begins at the oldest entry again, and so meets what this one left.
pub struct Sweep<'a, E, P> {
    engine: &'a E,
    replicas: Pass<ReplicaRetention, ReplicaId>,
    requests: Pass<RequestRetention, RequestKey>,
    scopes: Pass<ScopeRetention<'a, P>, ScopeKey>,
}

impl<'a, S, R, C, I, E, P, Rt> Sweep<'a, Engine<S, R, C, I, E, P, Rt>, P>
where
    S: Store,
    P: Projection<S::Write>,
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

// One kind's way through its expired entries: the keys its last batch found, the batches that failed so far,
// and whether there are more. A batch goes on after the last of those keys, whatever became of them: one that
// failed would stop everything behind it, and PostgreSQL keeps the index entries of what it deleted while
// any older snapshot is open, so a batch that began at the oldest again would walk all of them.
pub struct Pass<K, Key> {
    kind: K,
    found: Vec<Dated<Key>>,
    failures: usize,
    more: bool,
}

impl<K, Key: Clone> Pass<K, Key> {
    pub const ADAPTER: &'static str = "sweep";

    // Twice the server's own bound on a statement, so one that takes too long fails there first, and only a
    // server that answers nothing, or a batch of many slow statements, is given up here.
    pub const PATIENCE: Duration = SWEEP_TIMEOUT.saturating_mul(2);

    pub fn new(kind: K) -> Self {
        Self {
            kind,
            found: Vec::new(),
            failures: 0,
            more: true,
        }
    }

    // The kind's batch, told by its counts or by its failure, or none once its last had no more behind it.
    // Neither its failure nor its silence keeps the next kind from its turn.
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

    // One batch in a transaction of its own, whose end is awaited before this answers: the next batch finds the
    // place free, and knows which of the two it was, a ROLLBACK or a COMMIT.
    //
    // A batch that failed with keys found may have failed by them, whatever the failure says, so the pass goes
    // on behind them, until as many as `SWEEP_FAILURES` say that it is the store. One that found none has
    // nothing to go on behind.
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

        let mut transaction = match Self::ended(store.write()).await {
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

    // The one way an entry is removed: the sweep's place claimed, the keys found, their entries locked and
    // read again, and those still past the horizon removed in the same transaction. None where another sweep
    // holds the place.
    pub async fn write_removals<W: WriteTransaction>(
        &mut self,
        after: Option<&Dated<Key>>,
        horizon: Horizon,
        transaction: &mut W,
    ) -> Result<Option<Removals>, StoreFault>
    where
        K: Retention<W, Key = Key>,
    {
        if !transaction.claim_sweep(SWEEP_TIMEOUT).await? {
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

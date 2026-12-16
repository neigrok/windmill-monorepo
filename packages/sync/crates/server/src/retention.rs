use std::future::Future;
use std::time::Duration;

use sync_core::clock::EpochMs;
use sync_core::id::{ReplicaId, ScopeKey};
use sync_core::limits::{
    LAST_SEEN_STEP, REPLICA_GC, REQUEST_RETENTION, SCOPE_HORIZON, SWEEP_BATCH, SWEEP_SCOPES,
};

use crate::errors::StoreFault;
use crate::ports::product::Projection;
use crate::ports::store::{
    Batch, Dated, HeldScope, LockMode, Replica, ReplicaRepository, RequestKey, RequestRepository,
    ScopeLocks, ScopeRepository, ScopeState, WriteTransaction,
};

// What one sweep keeps and for how long. It names the keys that look expired, reads their entries under
// their locks and puts the end of the expired ones in the batch. The sweep alone decides which those are:
// a kind is handed them as `Expired`, which it cannot make.
pub trait Retention<W: WriteTransaction>: Send + Sync {
    type Key: Clone + Send + Sync;
    type Entry: Send;

    const NAME: &'static str;
    const KEPT: Duration;
    const BATCH: usize;

    // At most `limit` keys kept since before this time, the oldest first and those after the given one
    // alone, locking none.
    fn find(
        &self,
        after: Option<&Dated<Self::Key>>,
        before: EpochMs,
        limit: usize,
        transaction: &mut W,
    ) -> impl Future<Output = Result<Vec<Dated<Self::Key>>, StoreFault>> + Send;

    // The entries still there, each as it stands under a lock its every writer takes.
    fn lock(
        &self,
        keys: &[Self::Key],
        transaction: &mut W,
    ) -> impl Future<Output = Result<Vec<Self::Entry>, StoreFault>> + Send;

    // When the entry's time began, or none for one that has nothing to lose.
    fn kept_since(&self, entry: &Self::Entry) -> Option<EpochMs>;

    fn remove(
        &self,
        expired: Vec<Expired<Self::Entry>>,
        batch: &mut Batch,
        transaction: &mut W,
    ) -> impl Future<Output = Result<(), StoreFault>> + Send;
}

// The time before which a kind's entries are expired: its whole retention ago, to the millisecond.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Horizon(EpochMs);

impl Horizon {
    // None where the retention is longer than all the time there has been.
    pub fn new(now: EpochMs, kept: Duration) -> Option<Self> {
        now.before(kept).map(Self)
    }

    pub fn at(self) -> EpochMs {
        self.0
    }

    pub fn expired<E>(self, entry: E, kept_since: Option<EpochMs>) -> Option<Expired<E>> {
        kept_since.filter(|since| *since < self.0).map(|_| Expired(entry))
    }
}

// An entry past its horizon, as `Horizon::expired` alone tells it.
#[derive(Debug, PartialEq)]
pub struct Expired<E>(E);

impl<E> Expired<E> {
    pub fn entry(&self) -> &E {
        &self.0
    }

    pub fn into_entry(self) -> E {
        self.0
    }
}

// G3: a replica no push has bound for `REPLICA_GC` goes with every result it holds. Its date may be up to
// `LAST_SEEN_STEP` older than its last bind (`Replica::seen`), so it is kept that much longer.
pub struct ReplicaRetention;

impl<W: WriteTransaction> Retention<W> for ReplicaRetention {
    type Key = ReplicaId;
    type Entry = Replica;

    const NAME: &'static str = "replicas";
    const KEPT: Duration = REPLICA_GC.saturating_add(LAST_SEEN_STEP);
    const BATCH: usize = SWEEP_BATCH;

    async fn find(
        &self,
        after: Option<&Dated<ReplicaId>>,
        before: EpochMs,
        limit: usize,
        transaction: &mut W,
    ) -> Result<Vec<Dated<ReplicaId>>, StoreFault> {
        transaction.replicas().find_seen_before(after, before, limit).await
    }

    async fn lock(
        &self,
        keys: &[ReplicaId],
        transaction: &mut W,
    ) -> Result<Vec<Replica>, StoreFault> {
        transaction.replicas().lock_all(keys).await
    }

    fn kept_since(&self, replica: &Replica) -> Option<EpochMs> {
        Some(replica.last_seen())
    }

    async fn remove(
        &self,
        expired: Vec<Expired<Replica>>,
        batch: &mut Batch,
        _: &mut W,
    ) -> Result<(), StoreFault> {
        for replica in &expired {
            batch.drop_replica(*replica.entry().id());
        }

        Ok(())
    }
}

// G4: a request older than `REQUEST_RETENTION` goes with its parts and its answer, which its row holds.
pub struct RequestRetention;

impl<W: WriteTransaction> Retention<W> for RequestRetention {
    type Key = RequestKey;
    type Entry = (RequestKey, EpochMs);

    const NAME: &'static str = "requests";
    const KEPT: Duration = REQUEST_RETENTION;
    const BATCH: usize = SWEEP_BATCH;

    async fn find(
        &self,
        after: Option<&Dated<RequestKey>>,
        before: EpochMs,
        limit: usize,
        transaction: &mut W,
    ) -> Result<Vec<Dated<RequestKey>>, StoreFault> {
        transaction.requests().find_started_before(after, before, limit).await
    }

    async fn lock(
        &self,
        keys: &[RequestKey],
        transaction: &mut W,
    ) -> Result<Vec<(RequestKey, EpochMs)>, StoreFault> {
        let started = transaction.requests().lock_started(keys).await?;
        Ok(started.into_iter().collect())
    }

    fn kept_since(&self, (_, started_at): &(RequestKey, EpochMs)) -> Option<EpochMs> {
        Some(*started_at)
    }

    async fn remove(
        &self,
        expired: Vec<Expired<(RequestKey, EpochMs)>>,
        batch: &mut Batch,
        _: &mut W,
    ) -> Result<(), StoreFault> {
        for request in expired {
            let (key, _) = request.into_entry();
            batch.drop_request(key);
        }

        Ok(())
    }
}

// G5: a scope dead for `SCOPE_HORIZON` loses its rows, its spent ids and its kept revisions, and what the
// product keeps of it. Its head stays, purged, so its key is never created again.
pub struct ScopeRetention<'a, P> {
    projection: &'a P,
}

impl<'a, P> ScopeRetention<'a, P> {
    pub fn new(projection: &'a P) -> Self {
        Self { projection }
    }
}

impl<W: WriteTransaction, P: Projection<W>> Retention<W> for ScopeRetention<'_, P> {
    type Key = ScopeKey;
    type Entry = HeldScope;

    const NAME: &'static str = "scopes";
    const KEPT: Duration = SCOPE_HORIZON;
    const BATCH: usize = SWEEP_SCOPES;

    async fn find(
        &self,
        after: Option<&Dated<ScopeKey>>,
        before: EpochMs,
        limit: usize,
        transaction: &mut W,
    ) -> Result<Vec<Dated<ScopeKey>>, StoreFault> {
        transaction.scopes().find_dead_before(after, before, limit).await
    }

    // §4.2: the mode that waits for every admission that holds the scope, whatever it holds it for, so
    // none that read an id here is still open when the id is freed.
    async fn lock(
        &self,
        keys: &[ScopeKey],
        transaction: &mut W,
    ) -> Result<Vec<HeldScope>, StoreFault> {
        let mut locks = ScopeLocks::new();
        for key in keys {
            locks.lock(key.clone(), LockMode::Update);
        }

        transaction.scopes().lock(&locks).await
    }

    fn kept_since(&self, scope: &HeldScope) -> Option<EpochMs> {
        match scope.head().state() {
            ScopeState::Dead { at } => Some(at),
            ScopeState::Alive | ScopeState::Purged { .. } => None,
        }
    }

    async fn remove(
        &self,
        expired: Vec<Expired<HeldScope>>,
        batch: &mut Batch,
        transaction: &mut W,
    ) -> Result<(), StoreFault> {
        let mut purged = Vec::new();
        for head in expired.into_iter().filter_map(|scope| scope.into_entry().into_head().purged())
        {
            purged.push(head.key().clone());
            batch.purge(head);
        }

        self.projection.scopes_purged(&purged, transaction).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_entry_expires_a_millisecond_past_its_whole_retention_and_one_without_a_time_never() {
        let now = EpochMs::new(100_000).unwrap();
        let horizon = Horizon::new(now, Duration::from_secs(90)).unwrap();

        let told = [Some(9_999), Some(10_000), Some(10_001), None].map(|since| {
            let since = since.map(|ms| EpochMs::new(ms).unwrap());
            horizon.expired("Big task", since).map(Expired::into_entry)
        });

        assert_eq!(told, [Some("Big task"), None, None, None]);
    }

    #[test]
    fn nothing_is_past_a_retention_longer_than_the_time_there_has_been() {
        let now = EpochMs::new(89_999).unwrap();

        let horizons = [89_999, 90_000].map(|kept| Horizon::new(now, Duration::from_millis(kept)));

        assert_eq!(horizons, [Some(Horizon(EpochMs::ZERO)), None]);
    }
}

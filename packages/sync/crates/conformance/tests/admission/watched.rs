use std::collections::BTreeMap;
use std::future::{self, Future};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use sync_core::clock::EpochMs;
use sync_core::declarations::fields::FieldDecl;
use sync_core::declarations::registry::Registry;
use sync_core::id::{AccountId, RecordId, RecordKey, ReplicaId, ScopeKey, TreeId, TypeId};
use sync_core::jcs::Canonical;
use sync_core::seq::Serial;
use sync_probe::tables::{Branch, ProbeTables, ProbeWrite};
use sync_server::access::Writable;
use sync_server::errors::{AdapterReport, FaultCause, OpenError, StoreFault, TransientCause};
use sync_server::ports::store::{
    Account, AccountFence, AccountRepository, AccountState, Batch, Bound, Dated, Epoch,
    FenceRepository, Footprint, FoundRows, HeldScope, Removals, Replica, ReplicaRepository,
    Request, RequestKey, RequestRepository, ResultKey, ResultRepository, Revision, RevisionKey,
    RevisionRepository, RowAddress, RowRepository, ScopeHead, ScopeLocks, ScopeRepository,
    SerialGroup, Store, StoredResult, StoredRow, WriteTransaction,
};
use tokio::sync::Notify;

// What a test watches in the store: each call by name, an injected fault, one held call, one cut and one lie.
#[derive(Default)]
pub struct Watch {
    calls: Mutex<Vec<&'static str>>,
    fault: Mutex<Option<Injected>>,
    pause: Mutex<Option<Pause>>,
    cut: Mutex<Option<Cut>>,
    at_the_cut: Notify,
    answered_as: Mutex<Option<AccountId>>,
}

// Fails every call by a name, the next one by it, or the k-th since cleared; panics by name; or goes silent at a call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Injected {
    Transient(&'static str),
    TransientNth(usize),
    Fault(&'static str),
    FaultOnce(&'static str),
    FaultNth(usize),
    Panic(&'static str),
    Silent(&'static str),
}

// Where work is cut off, by its store calls since cleared: before the k-th one, or once it has answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cut {
    Before(usize),
    After(usize),
}

// At the point by that name, or at the next one of all.
struct Pause {
    at: Option<&'static str>,
    passes: usize,
    valve: Arc<tokio::sync::Mutex<()>>,
}

impl Watch {
    pub fn calls(&self) -> Vec<&'static str> {
        self.calls.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub fn clear(&self) {
        self.calls.lock().unwrap_or_else(PoisonError::into_inner).clear();
    }

    pub fn inject(&self, injected: Option<Injected>) {
        *self.fault.lock().unwrap_or_else(PoisonError::into_inner) = injected;
    }

    // A read of an owner's overlays by ref answers this account's instead, as a store that mixed up owners would.
    pub fn answer_as(&self, account: AccountId) {
        *self.answered_as.lock().unwrap_or_else(PoisonError::into_inner) = Some(account);
    }

    // The next call by this name waits on the valve, which the test holds until it lets it go.
    pub fn pause(&self, at: &'static str, valve: Arc<tokio::sync::Mutex<()>>) {
        self.pause_after(0, at, valve);
    }

    // The call by this name that comes after `passes` others waits on the valve.
    pub fn pause_after(&self, passes: usize, at: &'static str, valve: Arc<tokio::sync::Mutex<()>>) {
        let at = Some(at);
        let pause = Pause { at, passes, valve };
        *self.pause.lock().unwrap_or_else(PoisonError::into_inner) = Some(pause);
    }

    // The very next call waits on the valve.
    pub fn pause_next(&self, valve: Arc<tokio::sync::Mutex<()>>) {
        let pause = Pause {
            at: None,
            passes: 0,
            valve,
        };
        *self.pause.lock().unwrap_or_else(PoisonError::into_inner) = Some(pause);
    }

    // Returns once the paused call waits on its valve; a call that never gets there fails its test.
    pub async fn reach_pause(&self) {
        let paused = async {
            while self.pause.lock().unwrap_or_else(PoisonError::into_inner).is_some() {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(20), paused).await.unwrap();
    }

    // Runs work as far as the cut and drops it there: its output, if it ends before it gets that far.
    pub async fn cut_off<F: Future>(&self, cut: Cut, work: F) -> Option<F::Output> {
        *self.cut.lock().unwrap_or_else(PoisonError::into_inner) = Some(cut);
        let output = tokio::select! {
            output = work => Some(output),
            () = self.at_the_cut.notified() => None,
        };

        *self.cut.lock().unwrap_or_else(PoisonError::into_inner) = None;
        output
    }

    async fn enter(&self, call: &'static str) -> Result<(), StoreFault> {
        let nth = {
            let mut calls = self.calls.lock().unwrap_or_else(PoisonError::into_inner);
            calls.push(call);
            calls.len()
        };
        self.pass(call).await;
        self.stop_at(Cut::Before(nth)).await;

        let injected = {
            let mut fault = self.fault.lock().unwrap_or_else(PoisonError::into_inner);
            let once = matches!(*fault, Some(Injected::FaultOnce(at)) if at == call);
            if once { fault.take() } else { *fault }
        };
        let (transient, hit) = match injected {
            Some(Injected::Transient(at)) => (true, at == call),
            Some(Injected::TransientNth(k)) => (true, k == nth),
            Some(Injected::Fault(at) | Injected::FaultOnce(at)) => (false, at == call),
            Some(Injected::FaultNth(k)) => (false, k == nth),
            Some(Injected::Panic(at)) if at == call => panic!("a panic injected at {call}"),
            Some(Injected::Silent(at)) if self.calls().contains(&at) => future::pending().await,
            Some(Injected::Panic(_) | Injected::Silent(_)) => (false, false),
            None => (false, false),
        };
        if !hit {
            return Ok(());
        }

        if transient {
            let report = AdapterReport::new("watched", &format!("a deadlock injected at {call}"));
            return Err(StoreFault::Transient(TransientCause::Deadlock(report)));
        }
        let report = AdapterReport::new("watched", &format!("a timeout injected at {call}"));
        Err(StoreFault::Fault(FaultCause::StatementTimeout(report)))
    }

    // What the call entered last has answered.
    async fn leave<T>(&self, answered: T) -> T {
        let nth = self.calls.lock().unwrap_or_else(PoisonError::into_inner).len();
        self.stop_at(Cut::After(nth)).await;
        answered
    }

    // Work that has come to its cut goes no further: whoever runs it drops it here.
    async fn stop_at(&self, reached: Cut) {
        let cut = *self.cut.lock().unwrap_or_else(PoisonError::into_inner);
        if cut == Some(reached) {
            self.at_the_cut.notify_one();
            future::pending().await
        }
    }

    // A point a test may hold, such as after a commit, which is no call of the store's.
    pub async fn pass(&self, point: &'static str) {
        let paused = {
            let mut pause = self.pause.lock().unwrap_or_else(PoisonError::into_inner);
            match &mut *pause {
                Some(next) if next.at.is_some_and(|at| at != point) => None,
                Some(next) if next.passes > 0 => {
                    next.passes -= 1;
                    None
                }
                Some(_) => pause.take(),
                None => None,
            }
        };
        if let Some(pause) = paused {
            let _passed = pause.valve.lock().await;
        }
    }
}

// A store whose every call the watch sees first.
pub struct WatchedStore<S> {
    store: S,
    watch: Arc<Watch>,
}

impl<S> WatchedStore<S> {
    pub fn new(store: S, watch: Arc<Watch>) -> Self {
        Self { store, watch }
    }

    pub fn store(&self) -> &S {
        &self.store
    }
}

impl<S: Store> Store for WatchedStore<S> {
    type ProductStorage = WatchedProductStorage<S::Write>;
    type Write = WatchedWrite<S::Write>;
    type Read = S::Read;

    fn registry(&self) -> &Arc<Registry> {
        self.store.registry()
    }

    async fn write(&self, account: &AccountId, epoch: &Epoch) -> Result<Self::Write, OpenError> {
        self.watch.enter("write").await?;
        let transaction = self.watch.leave(self.store.write(account, epoch).await).await?;
        Ok(WatchedWrite::new(transaction, Arc::clone(&self.watch)))
    }

    async fn maintain(&self) -> Result<Self::Write, StoreFault> {
        self.watch.enter("maintain").await?;
        let transaction = self.watch.leave(self.store.maintain().await).await?;
        Ok(WatchedWrite::new(transaction, Arc::clone(&self.watch)))
    }

    async fn read(&self) -> Result<Self::Read, StoreFault> {
        self.store.read().await
    }
}

// A write the watch sees first; its product storage holds the watched write, so the product is lent that alone.
pub struct WatchedWrite<W> {
    storage: WatchedProductStorage<W>,
}

impl<W> WatchedWrite<W> {
    pub fn new(transaction: W, watch: Arc<Watch>) -> Self {
        Self {
            storage: WatchedProductStorage::new(transaction, watch),
        }
    }
}

// The watch sees each product call, then the write's storage answers; lending the write would leak engine repositories.
pub struct WatchedProductStorage<W> {
    transaction: W,
    watch: Arc<Watch>,
}

impl<W> WatchedProductStorage<W> {
    pub fn new(transaction: W, watch: Arc<Watch>) -> Self {
        Self { transaction, watch }
    }
}

// One of a transaction's repositories, seen through the watch.
pub struct Watched<'t, R> {
    repository: R,
    watch: &'t Watch,
}

impl<W: WriteTransaction> WriteTransaction for WatchedWrite<W> {
    type ProductStorage = WatchedProductStorage<W>;
    type Accounts<'t>
        = Watched<'t, W::Accounts<'t>>
    where
        Self: 't;
    type Scopes<'t>
        = Watched<'t, W::Scopes<'t>>
    where
        Self: 't;
    type Rows<'t>
        = Watched<'t, W::Rows<'t>>
    where
        Self: 't;
    type Revisions<'t>
        = Watched<'t, W::Revisions<'t>>
    where
        Self: 't;
    type Replicas<'t>
        = Watched<'t, W::Replicas<'t>>
    where
        Self: 't;
    type Results<'t>
        = Watched<'t, W::Results<'t>>
    where
        Self: 't;
    type Requests<'t>
        = Watched<'t, W::Requests<'t>>
    where
        Self: 't;
    type Fences<'t>
        = Watched<'t, W::Fences<'t>>
    where
        Self: 't;

    fn scopes(&mut self) -> Self::Scopes<'_> {
        Watched {
            repository: self.storage.transaction.scopes(),
            watch: &self.storage.watch,
        }
    }

    fn rows(&mut self) -> Self::Rows<'_> {
        Watched {
            repository: self.storage.transaction.rows(),
            watch: &self.storage.watch,
        }
    }

    fn revisions(&mut self) -> Self::Revisions<'_> {
        Watched {
            repository: self.storage.transaction.revisions(),
            watch: &self.storage.watch,
        }
    }

    fn replicas(&mut self) -> Self::Replicas<'_> {
        Watched {
            repository: self.storage.transaction.replicas(),
            watch: &self.storage.watch,
        }
    }

    fn results(&mut self) -> Self::Results<'_> {
        Watched {
            repository: self.storage.transaction.results(),
            watch: &self.storage.watch,
        }
    }

    fn requests(&mut self) -> Self::Requests<'_> {
        Watched {
            repository: self.storage.transaction.requests(),
            watch: &self.storage.watch,
        }
    }

    fn accounts(&mut self) -> Self::Accounts<'_> {
        Watched {
            repository: self.storage.transaction.accounts(),
            watch: &self.storage.watch,
        }
    }

    fn fences(&mut self) -> Self::Fences<'_> {
        Watched {
            repository: self.storage.transaction.fences(),
            watch: &self.storage.watch,
        }
    }

    async fn find_account_state(
        &mut self,
        account: &AccountId,
    ) -> Result<AccountState, StoreFault> {
        let WatchedProductStorage { transaction, watch } = &mut self.storage;
        watch.enter("find_account_state").await?;
        watch.leave(transaction.find_account_state(account).await).await
    }

    async fn find_footprint(&mut self, account: &AccountId) -> Result<Footprint, StoreFault> {
        let WatchedProductStorage { transaction, watch } = &mut self.storage;
        watch.enter("find_footprint").await?;
        watch.leave(transaction.find_footprint(account).await).await
    }

    fn product_storage(&mut self) -> &mut WatchedProductStorage<W> {
        &mut self.storage
    }

    async fn claim_sweep(&mut self) -> Result<bool, StoreFault> {
        let WatchedProductStorage { transaction, watch } = &mut self.storage;
        watch.enter("claim_sweep").await?;
        watch.leave(transaction.claim_sweep().await).await
    }

    async fn count_removals(&mut self, batch: &Batch) -> Result<Removals, StoreFault> {
        let WatchedProductStorage { transaction, watch } = &mut self.storage;
        watch.enter("count_removals").await?;
        watch.leave(transaction.count_removals(batch).await).await
    }

    async fn apply(&mut self, batch: Batch) -> Result<(), StoreFault> {
        let WatchedProductStorage { transaction, watch } = &mut self.storage;
        watch.enter("apply").await?;
        watch.leave(transaction.apply(batch).await).await
    }

    async fn commit(self, batch: Batch) -> Result<(), StoreFault> {
        let WatchedProductStorage { transaction, watch } = self.storage;
        watch.enter("commit").await?;
        watch.leave(transaction.commit(batch).await).await?;
        watch.pass("committed").await;
        Ok(())
    }

    async fn rollback(self) -> Result<(), StoreFault> {
        let WatchedProductStorage { transaction, watch } = self.storage;
        watch.enter("rollback").await?;
        watch.leave(transaction.rollback().await).await?;
        watch.pass("rolled back").await;
        Ok(())
    }
}

impl<R: ScopeRepository> ScopeRepository for Watched<'_, R> {
    async fn find(&mut self, keys: &[ScopeKey]) -> Result<Vec<ScopeHead>, StoreFault> {
        self.watch.enter("scopes.find").await?;
        self.watch.leave(self.repository.find(keys).await).await
    }

    async fn lock(&mut self, locks: &ScopeLocks) -> Result<Vec<HeldScope>, StoreFault> {
        self.watch.enter("scopes.lock").await?;
        self.watch.leave(self.repository.lock(locks).await).await
    }

    async fn find_owned(&mut self, owner: &AccountId) -> Result<Vec<ScopeHead>, StoreFault> {
        self.watch.enter("scopes.find_owned").await?;
        self.watch.leave(self.repository.find_owned(owner).await).await
    }

    async fn lock_with_overlays(&mut self, scope: &ScopeKey) -> Result<Vec<ScopeHead>, StoreFault> {
        self.watch.enter("scopes.lock_with_overlays").await?;
        self.watch.leave(self.repository.lock_with_overlays(scope).await).await
    }

    async fn lock_governed(&mut self, trees: &[Writable]) -> Result<Vec<ScopeHead>, StoreFault> {
        self.watch.enter("scopes.lock_governed").await?;
        self.watch.leave(self.repository.lock_governed(trees).await).await
    }

    async fn find_dead_before(
        &mut self,
        after: Option<&Dated<ScopeKey>>,
        before: EpochMs,
        limit: usize,
    ) -> Result<Vec<Dated<ScopeKey>>, StoreFault> {
        self.watch.enter("scopes.find_dead_before").await?;
        self.watch.leave(self.repository.find_dead_before(after, before, limit).await).await
    }
}

impl<R: RowRepository> RowRepository for Watched<'_, R> {
    async fn find(&mut self, rows: &[RowAddress]) -> Result<FoundRows, StoreFault> {
        self.watch.enter("rows.find").await?;
        self.repository.find(rows).await
    }

    async fn lock(&mut self, rows: &[RowAddress]) -> Result<Vec<StoredRow>, StoreFault> {
        self.watch.enter("rows.lock").await?;
        self.watch.leave(self.repository.lock(rows).await).await
    }

    async fn lock_ids(&mut self, keys: &[RecordKey]) -> Result<(), StoreFault> {
        self.watch.enter("rows.lock_ids").await?;
        self.watch.leave(self.repository.lock_ids(keys).await).await
    }

    async fn find_holders(&mut self, keys: &[RecordKey]) -> Result<Vec<RowAddress>, StoreFault> {
        self.watch.enter("rows.find_holders").await?;
        self.watch.leave(self.repository.find_holders(keys).await).await
    }

    async fn find_max_serials(
        &mut self,
        groups: &[SerialGroup],
    ) -> Result<BTreeMap<SerialGroup, Serial>, StoreFault> {
        self.watch.enter("rows.find_max_serials").await?;
        self.watch.leave(self.repository.find_max_serials(groups).await).await
    }

    async fn find_children(
        &mut self,
        parents: &[RowAddress],
        child_type: TypeId,
    ) -> Result<FoundRows, StoreFault> {
        self.watch.enter("rows.find_children").await?;
        self.watch.leave(self.repository.find_children(parents, child_type).await).await
    }

    async fn find_alive(&mut self, scope: &ScopeKey) -> Result<FoundRows, StoreFault> {
        self.watch.enter("rows.find_alive").await?;
        self.watch.leave(self.repository.find_alive(scope).await).await
    }

    async fn find_by_ref(
        &mut self,
        scope: &ScopeKey,
        field: &FieldDecl,
        ids: &[RecordId],
    ) -> Result<FoundRows, StoreFault> {
        self.watch.enter("rows.find_by_ref").await?;
        self.watch.leave(self.repository.find_by_ref(scope, field, ids).await).await
    }

    async fn find_by_type(
        &mut self,
        scope: &ScopeKey,
        type_id: TypeId,
    ) -> Result<FoundRows, StoreFault> {
        self.watch.enter("rows.find_by_type").await?;
        self.watch.leave(self.repository.find_by_type(scope, type_id).await).await
    }

    async fn find_in_overlays(
        &mut self,
        owner: &AccountId,
        type_id: TypeId,
    ) -> Result<FoundRows, StoreFault> {
        self.watch.enter("rows.find_in_overlays").await?;
        self.watch.leave(self.repository.find_in_overlays(owner, type_id).await).await
    }

    async fn find_by_ref_in_overlays(
        &mut self,
        owner: &AccountId,
        trees: &[TreeId],
        field: &FieldDecl,
        ids: &[RecordId],
    ) -> Result<FoundRows, StoreFault> {
        self.watch.enter("rows.find_by_ref_in_overlays").await?;
        let answered_as =
            self.watch.answered_as.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let owner = answered_as.unwrap_or_else(|| owner.clone());
        let found = self.repository.find_by_ref_in_overlays(&owner, trees, field, ids).await;
        self.watch.leave(found).await
    }
}

impl<R: RevisionRepository> RevisionRepository for Watched<'_, R> {
    async fn find(&mut self, keys: &[RevisionKey]) -> Result<Vec<Revision>, StoreFault> {
        self.watch.enter("revisions.find").await?;
        self.watch.leave(self.repository.find(keys).await).await
    }
}

impl<R: ReplicaRepository> ReplicaRepository for Watched<'_, R> {
    async fn bind(
        &mut self,
        replica: &ReplicaId,
        account: &AccountId,
        now: EpochMs,
    ) -> Result<Bound, StoreFault> {
        self.watch.enter("replicas.bind").await?;
        self.watch.leave(self.repository.bind(replica, account, now).await).await
    }

    async fn lock(&mut self, replica: &ReplicaId) -> Result<Option<Replica>, StoreFault> {
        self.watch.enter("replicas.lock").await?;
        self.watch.leave(self.repository.lock(replica).await).await
    }

    async fn find_seen_before(
        &mut self,
        after: Option<&Dated<ReplicaId>>,
        before: EpochMs,
        limit: usize,
    ) -> Result<Vec<Dated<ReplicaId>>, StoreFault> {
        self.watch.enter("replicas.find_seen_before").await?;
        self.watch.leave(self.repository.find_seen_before(after, before, limit).await).await
    }

    async fn lock_owned(&mut self, account: &AccountId) -> Result<Vec<ReplicaId>, StoreFault> {
        self.watch.enter("replicas.lock_owned").await?;
        self.watch.leave(self.repository.lock_owned(account).await).await
    }

    async fn lock_all(&mut self, replicas: &[ReplicaId]) -> Result<Vec<Replica>, StoreFault> {
        self.watch.enter("replicas.lock_all").await?;
        self.watch.leave(self.repository.lock_all(replicas).await).await
    }
}

impl<R: ResultRepository> ResultRepository for Watched<'_, R> {
    async fn find(&mut self, keys: &[ResultKey]) -> Result<Vec<StoredResult>, StoreFault> {
        self.watch.enter("results.find").await?;
        self.watch.leave(self.repository.find(keys).await).await
    }
}

impl<R: RequestRepository> RequestRepository for Watched<'_, R> {
    async fn lock(&mut self, key: &RequestKey) -> Result<Option<Request>, StoreFault> {
        self.watch.enter("requests.lock").await?;
        self.watch.leave(self.repository.lock(key).await).await
    }

    async fn find_started_before(
        &mut self,
        after: Option<&Dated<RequestKey>>,
        before: EpochMs,
        limit: usize,
    ) -> Result<Vec<Dated<RequestKey>>, StoreFault> {
        self.watch.enter("requests.find_started_before").await?;
        self.watch.leave(self.repository.find_started_before(after, before, limit).await).await
    }

    async fn lock_owned(&mut self, account: &AccountId) -> Result<Vec<RequestKey>, StoreFault> {
        self.watch.enter("requests.lock_owned").await?;
        self.watch.leave(self.repository.lock_owned(account).await).await
    }

    async fn lock_started(
        &mut self,
        keys: &[RequestKey],
    ) -> Result<BTreeMap<RequestKey, EpochMs>, StoreFault> {
        self.watch.enter("requests.lock_started").await?;
        self.watch.leave(self.repository.lock_started(keys).await).await
    }
}

impl<W: WriteTransaction<ProductStorage: ProbeTables>> ProbeTables for WatchedProductStorage<W> {
    async fn find_receipt(
        &mut self,
        scope: &ScopeKey,
        called: &str,
    ) -> Result<Option<Box<str>>, StoreFault> {
        self.watch.enter("product.find_receipt").await?;
        self.watch.leave(self.transaction.product_storage().find_receipt(scope, called).await).await
    }

    async fn find_copy(
        &mut self,
        scope: &ScopeKey,
        dst: &str,
    ) -> Result<Option<Box<str>>, StoreFault> {
        self.watch.enter("product.find_copy").await?;
        self.watch.leave(self.transaction.product_storage().find_copy(scope, dst).await).await
    }

    async fn find_branch(
        &mut self,
        scope: &ScopeKey,
        child: &str,
    ) -> Result<Option<Branch>, StoreFault> {
        self.watch.enter("product.find_branch").await?;
        self.watch.leave(self.transaction.product_storage().find_branch(scope, child).await).await
    }

    async fn find_open_run(&mut self, scope: &ScopeKey) -> Result<Option<RecordId>, StoreFault> {
        self.watch.enter("product.find_open_run").await?;
        self.watch.leave(self.transaction.product_storage().find_open_run(scope).await).await
    }

    async fn find_runs_started_by(
        &mut self,
        scope: &ScopeKey,
        at: EpochMs,
    ) -> Result<Vec<RecordId>, StoreFault> {
        self.watch.enter("product.find_runs_started_by").await?;
        self.watch
            .leave(self.transaction.product_storage().find_runs_started_by(scope, at).await)
            .await
    }

    async fn find_by_value(
        &mut self,
        scope: &ScopeKey,
        type_name: &str,
        value: &Canonical,
    ) -> Result<Option<RecordId>, StoreFault> {
        self.watch.enter("product.find_by_value").await?;
        self.watch
            .leave(self.transaction.product_storage().find_by_value(scope, type_name, value).await)
            .await
    }

    async fn write(&mut self, writes: &[ProbeWrite]) -> Result<(), StoreFault> {
        self.watch.enter("product.write").await?;
        self.watch.leave(self.transaction.product_storage().write(writes).await).await
    }

    async fn purge(&mut self, scopes: &[ScopeKey]) -> Result<(), StoreFault> {
        self.watch.enter("product.purge").await?;
        self.watch.leave(self.transaction.product_storage().purge(scopes).await).await
    }

    async fn forget(&mut self, account: &AccountId) -> Result<(), StoreFault> {
        self.watch.enter("product.forget").await?;
        self.watch.leave(self.transaction.product_storage().forget(account).await).await
    }
}

impl<R: FenceRepository> FenceRepository for Watched<'_, R> {
    async fn find(&mut self, account: &AccountId) -> Result<Option<AccountFence>, StoreFault> {
        self.watch.enter("fences.find").await?;
        self.watch.leave(self.repository.find(account).await).await
    }
}

impl<R: AccountRepository> AccountRepository for Watched<'_, R> {
    async fn lock(&mut self, account: &AccountId) -> Result<(), StoreFault> {
        self.watch.enter("accounts.lock").await?;
        self.watch.leave(self.repository.lock(account).await).await
    }

    async fn find(&mut self, ids: &[AccountId]) -> Result<Vec<Account>, StoreFault> {
        self.watch.enter("accounts.find").await?;
        self.watch.leave(self.repository.find(ids).await).await
    }
}

use std::collections::BTreeMap;
use std::future::{self, Future};
use std::pin::pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::task::Poll;

use sync_core::clock::EpochMs;
use sync_core::declarations::registry::Registry;
use sync_core::id::{AccountId, RecordId, ScopeKey};
use sync_core::jcs::Canonical;
use sync_core::limits::PUSH_WORK;
use sync_memory::clock::MemoryClock;
use sync_probe::tables::{Branch, ProbeTables, ProbeWrite};
use sync_server::errors::{AdapterReport, FaultCause, OpenError, StoreFault, TransientCause};
use sync_server::ports::clock::Clock;
use sync_server::ports::store::{
    Batch, Removals, RequestPart, RequestState, Store, TableWrite, WriteTransaction,
};

// What becomes of a commit: a crash right after it, a failure in its place, or the whole work of a push.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cut {
    Crash,
    Transient,
    Fault,
    Slow,
}

// Where a run cuts its commits, each told by what it stores: the part k of a running call, or the
// intent n of a replica. Its budget is how many intents a push admits before its work bound is spent.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cuts {
    cuts: BTreeMap<u64, Cut>,
    budget: Option<u64>,
    admitted: u64,
}

impl Cuts {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_cut(mut self, at: u64, cut: Cut) -> Self {
        self.cuts.insert(at, cut);
        self
    }

    pub fn with_budget(self, budget: u64) -> Self {
        Self {
            budget: Some(budget),
            ..self
        }
    }

    // The commit of this batch, cut or let through. A result its faults were counted for is no admission
    // of its intent: it is cut no more, and its budget is spent when it answers.
    pub fn take(&mut self, batch: &Batch) -> Option<Cut> {
        let requests = batch.requests().values().filter_map(|write| match write {
            TableWrite::Put(request) => Some(request),
            TableWrite::Delete => None,
        });
        let part = requests.into_iter().find_map(|request| match request.state() {
            RequestState::Running => request.parts().last().map(RequestPart::k),
            RequestState::Done(_) => None,
        });
        if let Some(k) = part {
            return self.cuts.get(&k).copied();
        }

        let mut results = batch.results().values().flat_map(|write| write.results().values());
        let stored = results.next()?;
        let cut = self.cuts.get(&stored.key().n().get()).copied();
        if stored.faults() == 0 && cut.is_some() {
            return cut;
        }

        self.admitted += u64::from(stored.result().is_some());
        (self.budget == Some(self.admitted)).then_some(Cut::Slow)
    }
}

// A store whose commits a corpus run cuts and times.
pub struct CutStore<S> {
    store: S,
    cuts: Arc<Mutex<Cuts>>,
    crashed: Arc<AtomicBool>,
    wall: Arc<MemoryClock>,
}

impl<S> CutStore<S> {
    pub fn new(store: S, wall: Arc<MemoryClock>) -> Self {
        Self {
            store,
            cuts: Arc::new(Mutex::new(Cuts::new())),
            crashed: Arc::new(AtomicBool::new(false)),
            wall,
        }
    }

    pub fn store(&self) -> &S {
        &self.store
    }

    // Runs work whose commits are cut here: its output, or none where it crashed and is dropped.
    pub async fn run<F: Future>(&self, cuts: Cuts, work: F) -> Option<F::Output> {
        *self.cuts.lock().unwrap_or_else(PoisonError::into_inner) = cuts;
        self.crashed.store(false, Ordering::SeqCst);

        let mut work = pin!(work);
        let ended = future::poll_fn(|context| match work.as_mut().poll(context) {
            Poll::Ready(output) => Poll::Ready(Some(output)),
            Poll::Pending if self.crashed.load(Ordering::SeqCst) => Poll::Ready(None),
            Poll::Pending => Poll::Pending,
        });
        ended.await
    }
}

impl<S: Store> Store for CutStore<S> {
    type Write = CutWrite<S::Write>;
    type Read = S::Read;

    fn registry(&self) -> &Arc<Registry> {
        self.store.registry()
    }

    async fn write(&self, account: &AccountId) -> Result<Self::Write, OpenError> {
        Ok(CutWrite {
            transaction: self.store.write(account).await?,
            cuts: Arc::clone(&self.cuts),
            crashed: Arc::clone(&self.crashed),
            wall: Arc::clone(&self.wall),
        })
    }

    async fn maintain(&self) -> Result<Self::Write, StoreFault> {
        Ok(CutWrite {
            transaction: self.store.maintain().await?,
            cuts: Arc::clone(&self.cuts),
            crashed: Arc::clone(&self.crashed),
            wall: Arc::clone(&self.wall),
        })
    }

    async fn read(&self) -> Result<Self::Read, StoreFault> {
        self.store.read().await
    }
}

pub struct CutWrite<W> {
    transaction: W,
    cuts: Arc<Mutex<Cuts>>,
    crashed: Arc<AtomicBool>,
    wall: Arc<MemoryClock>,
}

impl<W: WriteTransaction> WriteTransaction for CutWrite<W> {
    type Meta<'t>
        = W::Meta<'t>
    where
        Self: 't;
    type Accounts<'t>
        = W::Accounts<'t>
    where
        Self: 't;
    type Scopes<'t>
        = W::Scopes<'t>
    where
        Self: 't;
    type Rows<'t>
        = W::Rows<'t>
    where
        Self: 't;
    type Revisions<'t>
        = W::Revisions<'t>
    where
        Self: 't;
    type Replicas<'t>
        = W::Replicas<'t>
    where
        Self: 't;
    type Results<'t>
        = W::Results<'t>
    where
        Self: 't;
    type Requests<'t>
        = W::Requests<'t>
    where
        Self: 't;

    fn meta(&mut self) -> Self::Meta<'_> {
        self.transaction.meta()
    }

    fn accounts(&mut self) -> Self::Accounts<'_> {
        self.transaction.accounts()
    }

    fn scopes(&mut self) -> Self::Scopes<'_> {
        self.transaction.scopes()
    }

    fn rows(&mut self) -> Self::Rows<'_> {
        self.transaction.rows()
    }

    fn revisions(&mut self) -> Self::Revisions<'_> {
        self.transaction.revisions()
    }

    fn replicas(&mut self) -> Self::Replicas<'_> {
        self.transaction.replicas()
    }

    fn results(&mut self) -> Self::Results<'_> {
        self.transaction.results()
    }

    fn requests(&mut self) -> Self::Requests<'_> {
        self.transaction.requests()
    }

    async fn claim_sweep(&mut self) -> Result<bool, StoreFault> {
        self.transaction.claim_sweep().await
    }

    async fn count_removals(&mut self, batch: &Batch) -> Result<Removals, StoreFault> {
        self.transaction.count_removals(batch).await
    }

    async fn apply(&mut self, batch: Batch) -> Result<(), StoreFault> {
        self.transaction.apply(batch).await
    }

    // A crash is a call that never goes on: the store that runs it drops it there.
    async fn commit(self, batch: Batch) -> Result<(), StoreFault> {
        let cut = self.cuts.lock().unwrap_or_else(PoisonError::into_inner).take(&batch);
        match cut {
            None => self.transaction.commit(batch).await,
            Some(Cut::Crash) => {
                self.transaction.commit(batch).await?;
                self.crashed.store(true, Ordering::SeqCst);
                future::pending().await
            }
            Some(Cut::Slow) => {
                self.transaction.commit(batch).await?;
                self.wall.set(self.wall.now().after(PUSH_WORK));
                Ok(())
            }
            Some(Cut::Transient) => {
                self.transaction.rollback().await?;
                let report = AdapterReport::new("cut", "a deadlock at the commit of an admission");
                Err(StoreFault::Transient(TransientCause::Deadlock(report)))
            }
            Some(Cut::Fault) => {
                self.transaction.rollback().await?;
                let report = AdapterReport::new("cut", "a timeout at the commit of an admission");
                Err(StoreFault::Fault(FaultCause::StatementTimeout(report)))
            }
        }
    }

    async fn rollback(self) -> Result<(), StoreFault> {
        self.transaction.rollback().await
    }
}

impl<W: ProbeTables> ProbeTables for CutWrite<W> {
    async fn find_receipt(
        &mut self,
        scope: &ScopeKey,
        called: &str,
    ) -> Result<Option<Box<str>>, StoreFault> {
        self.transaction.find_receipt(scope, called).await
    }

    async fn find_copy(
        &mut self,
        scope: &ScopeKey,
        dst: &str,
    ) -> Result<Option<Box<str>>, StoreFault> {
        self.transaction.find_copy(scope, dst).await
    }

    async fn find_branch(
        &mut self,
        scope: &ScopeKey,
        child: &str,
    ) -> Result<Option<Branch>, StoreFault> {
        self.transaction.find_branch(scope, child).await
    }

    async fn find_open_run(&mut self, scope: &ScopeKey) -> Result<Option<RecordId>, StoreFault> {
        self.transaction.find_open_run(scope).await
    }

    async fn find_runs_started_by(
        &mut self,
        scope: &ScopeKey,
        at: EpochMs,
    ) -> Result<Vec<RecordId>, StoreFault> {
        self.transaction.find_runs_started_by(scope, at).await
    }

    async fn find_by_value(
        &mut self,
        scope: &ScopeKey,
        type_name: &str,
        value: &Canonical,
    ) -> Result<Option<RecordId>, StoreFault> {
        self.transaction.find_by_value(scope, type_name, value).await
    }

    async fn write(&mut self, writes: &[ProbeWrite]) -> Result<(), StoreFault> {
        self.transaction.write(writes).await
    }

    async fn purge(&mut self, scopes: &[ScopeKey]) -> Result<(), StoreFault> {
        self.transaction.purge(scopes).await
    }

    async fn forget(&mut self, account: &AccountId) -> Result<(), StoreFault> {
        self.transaction.forget(account).await
    }
}

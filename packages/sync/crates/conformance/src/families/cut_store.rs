use std::future;
use std::sync::{Arc, Mutex, PoisonError};

use sync_core::clock::EpochMs;
use sync_core::declarations::registry::Registry;
use sync_core::id::{RecordId, ScopeKey};
use sync_core::jcs::Canonical;
use sync_probe::tables::{Branch, ProbeTables, ProbeWrite};
use sync_server::errors::{AdapterReport, FaultCause, StoreFault, TransientCause};
use sync_server::ports::store::{Batch, RequestPart, RequestState, Store, WriteTransaction};

// Where a vector cuts a call short: right after part k's commit, or in its place by a failure.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cuts {
    crash_after: Option<u64>,
    transient_at: Option<u64>,
    fault_at: Option<u64>,
}

impl Cuts {
    pub fn new(crash_after: Option<u64>, transient_at: Option<u64>, fault_at: Option<u64>) -> Self {
        Self {
            crash_after,
            transient_at,
            fault_at,
        }
    }
}

// A store whose commits a vector cuts, told apart by the running request's part each one stores.
pub struct CutStore<S> {
    store: S,
    cuts: Mutex<Cuts>,
}

impl<S> CutStore<S> {
    pub fn new(store: S) -> Self {
        Self {
            store,
            cuts: Mutex::new(Cuts::default()),
        }
    }

    pub fn store(&self) -> &S {
        &self.store
    }

    pub fn cut(&self, cuts: Cuts) {
        *self.cuts.lock().unwrap_or_else(PoisonError::into_inner) = cuts;
    }
}

impl<S: Store> Store for CutStore<S> {
    type Write = CutWrite<S::Write>;
    type Read = S::Read;

    fn registry(&self) -> &Arc<Registry> {
        self.store.registry()
    }

    async fn write(&self) -> Result<Self::Write, StoreFault> {
        let transaction = self.store.write().await?;
        let cuts = *self.cuts.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(CutWrite { transaction, cuts })
    }

    async fn read(&self) -> Result<Self::Read, StoreFault> {
        self.store.read().await
    }
}

pub struct CutWrite<W> {
    transaction: W,
    cuts: Cuts,
}

impl<W: WriteTransaction> WriteTransaction for CutWrite<W> {
    type Meta<'t>
        = W::Meta<'t>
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

    // A crash is a call that never goes on: whoever polls it drops it there.
    async fn commit(self, batch: Batch) -> Result<(), StoreFault> {
        let stored_part = batch.requests().values().find_map(|request| match request.state() {
            RequestState::Running => request.parts().last().map(RequestPart::k),
            RequestState::Done(_) => None,
        });

        if stored_part.is_some() && stored_part == self.cuts.transient_at {
            self.transaction.rollback().await?;
            let report = AdapterReport::new("cut", "a deadlock at the commit of a call's part");
            return Err(StoreFault::Transient(TransientCause::Deadlock(report)));
        }
        if stored_part.is_some() && stored_part == self.cuts.fault_at {
            self.transaction.rollback().await?;
            let report = AdapterReport::new("cut", "a timeout at the commit of a call's part");
            return Err(StoreFault::Fault(FaultCause::StatementTimeout(report)));
        }

        self.transaction.commit(batch).await?;
        if stored_part.is_some() && stored_part == self.cuts.crash_after {
            future::pending::<()>().await;
        }
        Ok(())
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
}

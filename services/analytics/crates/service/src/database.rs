use crate::Pace;
use crate::cycle::Progress;
use crate::telemetry::{self, Door, Failure};
use analytics_storage::{Lock, LockAttempt, Store, StoreError};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{Mutex, watch};
use tokio_util::sync::CancellationToken;

// One stretch of holding the lock or of not holding it, numbered: each take and each loss begins the next (INV-8).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Term(u64);

#[derive(Clone, Copy, Debug, Default)]
struct Tenure {
    term: Term,
    held: bool,
}

// The terms the lock is held in, and the lock's own session while it is held. Every write to an alert commits on the
// session, one at a time, so it commits only while this process holds the lock (INV-8). The session's mutex is fair, so
// work waits only behind the work queued before it.
struct Tenancy {
    tenure: watch::Sender<Tenure>,
    session: Mutex<Option<Lock>>,
}

impl Tenancy {
    // Begins the next term, of holding or of not holding, unless one of that kind is under way.
    fn begin(&self, held: bool) {
        self.tenure.send_if_modified(|tenure| {
            if tenure.held == held {
                return false;
            }
            *tenure = Tenure {
                term: Term(tenure.term.0 + 1),
                held,
            };
            true
        });
    }
}

// The lock loop's side of the lock: it keeps the lock's session, proves it, and ends its terms.
pub struct Lease(Arc<Tenancy>);

// What a loop that acts reads of the lock: the term it holds the lock in now, and whether it still does as it commits,
// so whatever it began under a term a loss ended is never committed, even once the lock is taken again (INV-8).
#[derive(Clone)]
pub struct Holding(Arc<Tenancy>);

// What became of work fenced to a term: done on the lock's session; dropped because the term ended first; refused by the
// server, so none of it committed; or cut off by its deadline or its connection, so it may have committed or not, and
// its term ended with it.
#[derive(Debug, PartialEq, Eq)]
pub enum Fenced<T> {
    Done(T),
    Dropped,
    Failed(StoreError),
    Unknown(StoreError),
}

// The longest fenced work takes while `fencing` loops fence, its wait for the lock's session included: the work of each
// other loop and a beat ahead of it, then its own, each bounded by `pace.statement`. A beat waits as long, behind the
// work of every loop.
pub fn fenced_within(pace: Pace, fencing: u32) -> Duration {
    pace.statement * (fencing + 1)
}

impl Default for Lease {
    fn default() -> Self {
        Self(Arc::new(Tenancy {
            tenure: watch::Sender::new(Tenure::default()),
            session: Mutex::new(None),
        }))
    }
}

impl Lease {
    pub fn holding(&self) -> Holding {
        Holding(self.0.clone())
    }

    // Keeps the session that took the lock, for its beats and for the work fenced to its terms.
    pub async fn keep(&self, lock: Lock) {
        *self.0.session.lock().await = Some(lock);
    }

    // Beats the heartbeat on the lock's session, after the fenced work queued before it, and on a beat that lands begins
    // a term of holding unless one is under way; false once fenced work cut off on the session closed it. The term begins
    // while the session is still held, so fenced work that closed the session cannot be followed by a term on none.
    pub async fn prove(&self) -> Result<bool, StoreError> {
        let mut session = self.0.session.lock().await;
        let Some(lock) = session.as_mut() else {
            return Ok(false);
        };
        lock.beat().await?;
        self.0.begin(true);
        Ok(true)
    }

    // Ends the lock's session, which releases the lock, once any fenced work under way is done.
    pub async fn release(&self) {
        let lock = self.0.session.lock().await.take();
        if let Some(lock) = lock {
            lock.release().await;
        }
    }

    // A term of holding begins, unless one is already under way.
    pub fn hold(&self) {
        self.0.begin(true);
    }

    // The lock was lost or released: the term of holding ends.
    pub fn lose(&self) {
        self.0.begin(false);
    }
}

impl Holding {
    // The term the lock is held in now, or None while it is not held.
    pub fn term(&self) -> Option<Term> {
        let tenure = *self.0.tenure.borrow();
        tenure.held.then_some(tenure.term)
    }

    pub fn holds(&self, term: Term) -> bool {
        self.term() == Some(term)
    }

    // Waits until the lock is held. Once the lock loop has ended the service is ending, and it waits on.
    pub async fn taken(&self) {
        let _ = self
            .0
            .tenure
            .subscribe()
            .wait_for(|tenure| tenure.held)
            .await;
    }

    // Runs `work` on the lock's own session while the lock is held in `term`, so whatever it commits commits only while
    // this process holds the lock (INV-8); `within` bounds the work, and `fenced_within` the wait for the session too.
    // Work cut off leaves the session in a state no one knows, so it is never used again: the term ends before the
    // session closes, and the lock loop takes the lock anew on a session of its own.
    pub async fn fenced<T>(
        &self,
        term: Term,
        within: Duration,
        work: impl AsyncFnOnce(&mut Lock) -> Result<T, StoreError>,
    ) -> Fenced<T> {
        let mut session = self.0.session.lock().await;
        let Some(lock) = session.as_mut().filter(|_| self.holds(term)) else {
            return Fenced::Dropped;
        };
        let error = match tokio::time::timeout(within, work(lock)).await {
            Ok(Ok(done)) => return Fenced::Done(done),
            Ok(Err(error)) if !error.leaves_session_unknown() => return Fenced::Failed(error),
            Ok(Err(error)) => error,
            Err(_) => StoreError::Timeout,
        };
        self.0.begin(false);
        // Dropping the session closes its connection; the server ends it, and releases the lock, once its statement ends.
        drop(session.take());
        Fenced::Unknown(error)
    }
}

// Applies the migrations within `pace.migration`, trying again each `pace.retry` until they apply; false once stopped.
pub async fn migrate(store: &Store, pace: Pace, stop: &CancellationToken) -> bool {
    loop {
        let started = Instant::now();
        let migrated = stop
            .run_until_cancelled(async {
                let mut session = store
                    .connect(pace.migration)
                    .await
                    .map_err(|error| (Failure::StoreConnect(Door::Clock), error))?;
                let migrated = session.migrate().await;
                session.close().await;
                migrated.map_err(|error| (Failure::StoreMigrate, error))
            })
            .await;
        match migrated {
            None => return false,
            Some(Ok(())) => {
                tracing::info!(
                    operation = "store.migrate",
                    product = "analytics",
                    outcome = "ok",
                    duration_ms = started.elapsed().as_millis() as u64,
                    "migrated"
                );
                return true;
            }
            Some(Err((failure, error))) => telemetry::report_failure(failure, error.cause()),
        }
        if !rest(pace.retry, stop).await {
            return false;
        }
    }
}

// INV-8: waits while another process holds the lock, proves its session while held, and once lost claims nothing.
pub async fn hold_lock(
    store: Store,
    pace: Pace,
    lease: Lease,
    progress: Progress,
    stop: CancellationToken,
) {
    loop {
        match take(&store, pace, &stop).await {
            None => return,
            Some(Err((failure, error))) => telemetry::report_failure(failure, error.cause()),
            Some(Ok(lock)) => {
                tracing::info!(
                    operation = "lock.held",
                    product = "analytics",
                    "holds the lock"
                );
                lease.keep(lock).await;
                let failed = prove(pace, &lease, &progress, &stop).await;
                lease.lose();
                lease.release().await;
                if stop.is_cancelled() {
                    return;
                }
                tracing::warn!(
                    operation = "lock.lost",
                    product = "analytics",
                    "lost the lock's session"
                );
                // A session fenced work closed was reported by that work.
                if let Some(error) = failed {
                    telemetry::report_failure(Failure::StoreLock, error.cause());
                }
            }
        }
        if !rest(pace.retry, &stop).await {
            return;
        }
    }
}

// Asks for the lock on a session of its own each `pace.probe` until it is free, so no statement of it ever waits on the
// server; None once stopped.
async fn take(
    store: &Store,
    pace: Pace,
    stop: &CancellationToken,
) -> Option<Result<Lock, (Failure, StoreError)>> {
    stop.run_until_cancelled(async {
        let mut session = store
            .connect(pace.statement)
            .await
            .map_err(|error| (Failure::StoreConnect(Door::Clock), error))?;
        let mut waiting = false;
        loop {
            match session.try_lock().await {
                Err(error) => return Err((Failure::StoreLock, error)),
                Ok(LockAttempt::Held(lock)) => return Ok(lock),
                Ok(LockAttempt::Busy(busy)) => session = busy,
            }
            if !waiting {
                tracing::info!(
                    operation = "lock.wait",
                    product = "analytics",
                    "another process holds the lock"
                );
                waiting = true;
            }
            tokio::time::sleep(pace.probe).await;
        }
    })
    .await
}

// Proves the lock's session until a beat fails, which it returns, fenced work closes the session, or `stop`.
async fn prove(
    pace: Pace,
    lease: &Lease,
    progress: &Progress,
    stop: &CancellationToken,
) -> Option<StoreError> {
    loop {
        match stop.run_until_cancelled(lease.prove()).await {
            None | Some(Ok(false)) => return None,
            Some(Err(error)) => return Some(error),
            Some(Ok(true)) => {}
        }
        progress.made();
        if !rest(pace.probe, stop).await {
            return None;
        }
    }
}

// True once `period` has passed, false as soon as `stop` is cancelled.
async fn rest(period: Duration, stop: &CancellationToken) -> bool {
    tokio::time::timeout(period, stop.cancelled())
        .await
        .is_err()
}

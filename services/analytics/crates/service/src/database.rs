use crate::Pace;
use crate::cycle::Progress;
use crate::telemetry::{self, Failure};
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

// The lock's own session while it is held. Every write to an alert commits on it, one at a time, so it commits only
// while this process holds the lock (INV-8).
type Session = Arc<Mutex<Option<Lock>>>;

// The lock loop's side of the lock: it keeps the lock's session, and publishes each take and each loss.
pub struct Lease {
    tenure: watch::Sender<Tenure>,
    session: Session,
}

// What a loop that acts reads of the lock: the term it holds the lock in now, and whether it still does as it commits,
// so whatever it began under a term a loss ended is never committed, even once the lock is taken again (INV-8).
#[derive(Clone)]
pub struct Holding {
    tenure: watch::Receiver<Tenure>,
    session: Session,
}

// What became of work fenced to a term: done on the lock's session, dropped because the term ended first, or failed.
#[derive(Debug, PartialEq, Eq)]
pub enum Fenced<T> {
    Done(T),
    Dropped,
    Failed(StoreError),
}

impl Default for Lease {
    fn default() -> Self {
        Self {
            tenure: watch::Sender::new(Tenure::default()),
            session: Session::default(),
        }
    }
}

impl Lease {
    pub fn holding(&self) -> Holding {
        Holding {
            tenure: self.tenure.subscribe(),
            session: self.session.clone(),
        }
    }

    // Keeps the session that took the lock, for its beats and for the work fenced to its terms.
    pub async fn keep(&self, lock: Lock) {
        *self.session.lock().await = Some(lock);
    }

    // Beats the heartbeat on the lock's session, after any fenced work under way.
    pub async fn beat(&self) -> Result<(), StoreError> {
        match self.session.lock().await.as_mut() {
            Some(lock) => lock.beat().await,
            None => Err(StoreError::Connection),
        }
    }

    // Ends the lock's session, which releases the lock, once any fenced work under way is done.
    pub async fn release(&self) {
        let lock = self.session.lock().await.take();
        if let Some(lock) = lock {
            lock.release().await;
        }
    }

    // The lock's session was proven: a term of holding begins, unless one is already under way.
    pub fn hold(&self) {
        self.begin(true);
    }

    // The lock was lost or released: the term of holding ends.
    pub fn lose(&self) {
        self.begin(false);
    }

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

impl Holding {
    // The term the lock is held in now, or None while it is not held.
    pub fn term(&self) -> Option<Term> {
        let tenure = *self.tenure.borrow();
        tenure.held.then_some(tenure.term)
    }

    pub fn holds(&self, term: Term) -> bool {
        self.term() == Some(term)
    }

    // Waits until the lock is held. Once the lock loop has ended the service is ending, and it waits on.
    pub async fn taken(&mut self) {
        if self.tenure.wait_for(|tenure| tenure.held).await.is_err() {
            std::future::pending::<()>().await;
        }
    }

    // Runs `work` on the lock's own session while the lock is held in `term`, so whatever it commits commits only while
    // this process holds the lock (INV-8). `within` bounds the work; the wait for the session is for at most the one
    // beat or fenced work ahead of it.
    pub async fn fenced<T>(
        &self,
        term: Term,
        within: Duration,
        work: impl AsyncFnOnce(&mut Lock) -> Result<T, StoreError>,
    ) -> Fenced<T> {
        let mut session = self.session.lock().await;
        let Some(lock) = session.as_mut().filter(|_| self.holds(term)) else {
            return Fenced::Dropped;
        };
        match tokio::time::timeout(within, work(lock)).await {
            Err(_) => Fenced::Failed(StoreError::Timeout),
            Ok(Err(error)) => Fenced::Failed(error),
            Ok(Ok(done)) => Fenced::Done(done),
        }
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
                    .map_err(|error| (Failure::StoreConnect, error))?;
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
                let lost = prove(pace, &lease, &progress, &stop).await;
                lease.lose();
                lease.release().await;
                let Some(error) = lost else {
                    return;
                };
                tracing::warn!(
                    operation = "lock.lost",
                    product = "analytics",
                    "lost the lock's session"
                );
                telemetry::report_failure(Failure::StoreLock, error.cause());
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
            .map_err(|error| (Failure::StoreConnect, error))?;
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

// Beats the heartbeat on the lock's session until a beat fails, which it returns, or `stop`.
async fn prove(
    pace: Pace,
    lease: &Lease,
    progress: &Progress,
    stop: &CancellationToken,
) -> Option<StoreError> {
    loop {
        match stop.run_until_cancelled(lease.beat()).await {
            None => return None,
            Some(Err(error)) => return Some(error),
            Some(Ok(())) => {}
        }
        progress.made();
        lease.hold();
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

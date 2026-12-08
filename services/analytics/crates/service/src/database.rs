use crate::Pace;
use crate::cycle::Progress;
use crate::telemetry::{self, Failure};
use analytics_storage::{Lock, LockAttempt, Store, StoreError};
use std::time::{Duration, Instant};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

// Applies the migrations, trying again each `pace.retry` until they apply; false when stopped first.
pub async fn migrate(store: &Store, pace: Pace, stop: &CancellationToken) -> bool {
    loop {
        let started = Instant::now();
        let migrated = match store.connect().await {
            Err(error) => Err((Failure::StoreConnect, error)),
            Ok(mut session) => {
                let migrated = session.migrate().await;
                session.close().await;
                migrated.map_err(|error| (Failure::StoreMigrate, error))
            }
        };
        match migrated {
            Ok(()) => {
                tracing::info!(
                    operation = "store.migrate",
                    product = "analytics",
                    outcome = "ok",
                    duration_ms = started.elapsed().as_millis() as u64,
                    "migrated"
                );
                return true;
            }
            Err((failure, error)) => telemetry::report_failure(failure, error.cause()),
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
    held: watch::Sender<bool>,
    progress: Progress,
    stop: CancellationToken,
) {
    loop {
        match take(&store, &stop).await {
            Ok(None) => return,
            Err((failure, error)) => telemetry::report_failure(failure, error.cause()),
            Ok(Some(mut lock)) => {
                tracing::info!(
                    operation = "lock.held",
                    product = "analytics",
                    "holds the lock"
                );
                let lost = prove(&mut lock, pace, &held, &progress, &stop).await;
                held.send_replace(false);
                let Some(error) = lost else {
                    lock.release().await;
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

async fn take(
    store: &Store,
    stop: &CancellationToken,
) -> Result<Option<Lock>, (Failure, StoreError)> {
    let session = store
        .connect()
        .await
        .map_err(|error| (Failure::StoreConnect, error))?;
    let attempt = session
        .try_lock()
        .await
        .map_err(|error| (Failure::StoreLock, error))?;
    let waiting = match attempt {
        LockAttempt::Held(lock) => return Ok(Some(lock)),
        LockAttempt::Busy(waiting) => waiting,
    };
    tracing::info!(
        operation = "lock.wait",
        product = "analytics",
        "another process holds the lock"
    );
    tokio::select! {
        _ = stop.cancelled() => Ok(None),
        taken = waiting.wait() => taken.map(Some).map_err(|error| (Failure::StoreLock, error)),
    }
}

// Beats the heartbeat on the lock's session until a beat fails, which it returns, or `stop`.
async fn prove(
    lock: &mut Lock,
    pace: Pace,
    held: &watch::Sender<bool>,
    progress: &Progress,
    stop: &CancellationToken,
) -> Option<StoreError> {
    loop {
        if let Err(error) = lock.beat().await {
            return Some(error);
        }
        progress.made();
        held.send_replace(true);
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

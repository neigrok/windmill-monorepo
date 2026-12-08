use crate::Pace;
use crate::cycle::Progress;
use crate::telemetry::{self, Failure};
use analytics_storage::{Lock, LockAttempt, Store, StoreError};
use std::time::{Duration, Instant};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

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
    held: watch::Sender<bool>,
    progress: Progress,
    stop: CancellationToken,
) {
    loop {
        match take(&store, pace, &stop).await {
            None => return,
            Some(Err((failure, error))) => telemetry::report_failure(failure, error.cause()),
            Some(Ok(mut lock)) => {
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
    lock: &mut Lock,
    pace: Pace,
    held: &watch::Sender<bool>,
    progress: &Progress,
    stop: &CancellationToken,
) -> Option<StoreError> {
    loop {
        match stop.run_until_cancelled(lock.beat()).await {
            None => return None,
            Some(Err(error)) => return Some(error),
            Some(Ok(())) => {}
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

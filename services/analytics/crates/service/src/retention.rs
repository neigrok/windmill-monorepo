use crate::cycle::Progress;
use crate::database::Holding;
use crate::telemetry::{self, Door, Failure};
use crate::{Pace, unix_now};
use analytics_domain::Retention;
use analytics_storage::{Retained, Store};
use std::time::{Duration, Instant};
use tokio::time::MissedTickBehavior;
use tokio_util::sync::CancellationToken;

// The longest the loop goes without progress: a cycle's wait, then one pass.
pub fn bound(pace: Pace) -> Duration {
    pace.cycle + pace.retain_within
}

// Once each `pace.retain_every` while the lock is held, and as soon as it is taken: rolls each whole UTC day that has
// settled into its daily row and deletes the oldest whole day past SAMPLE_RETENTION (spec §4), on a session of its own,
// committed only while the lock is held still in the term the pass began in (INV-8).
pub async fn run(
    store: Store,
    pace: Pace,
    mut holding: Holding,
    progress: Progress,
    stop: CancellationToken,
) {
    let mut tick = tokio::time::interval(pace.retain_every);
    tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        let Some(term) = holding.term() else {
            progress.made();
            tokio::select! {
                _ = stop.cancelled() => return,
                _ = holding.taken() => tick.reset_immediately(),
                _ = tokio::time::sleep(pace.cycle) => {}
            }
            continue;
        };
        progress.made();
        tokio::select! {
            _ = stop.cancelled() => return,
            _ = tick.tick() => {}
            _ = tokio::time::sleep(pace.cycle) => continue,
        }
        let started = Instant::now();
        let retained = stop
            .run_until_cancelled(async {
                let mut session = store
                    .connect(pace.retain_within)
                    .await
                    .map_err(|error| (Failure::StoreConnect, error))?;
                let retained = session
                    .retain(Retention::at(unix_now()), || holding.holds(term))
                    .await;
                session.close().await;
                retained.map_err(|error| (Failure::StoreRetain, error))
            })
            .await;
        let duration_ms = started.elapsed().as_millis() as u64;
        match retained {
            None => return,
            Some(Ok(Retained::Kept {
                days,
                daily,
                deleted,
            })) => tracing::info!(
                operation = "samples.retain",
                product = "analytics",
                door = Door::Clock.as_str(),
                outcome = "ok",
                days,
                daily,
                deleted,
                duration_ms,
                "retained"
            ),
            Some(Ok(Retained::Dropped)) => tracing::warn!(
                operation = "samples.retain",
                product = "analytics",
                door = Door::Clock.as_str(),
                outcome = "dropped",
                cause = "lock_lost",
                duration_ms,
                "dropped"
            ),
            Some(Err((failure, error))) => {
                let operation = failure.as_str();
                let cause = error.cause();
                let sentry_event_id = telemetry::report(failure, cause);
                tracing::error!(
                    operation,
                    product = "analytics",
                    door = Door::Clock.as_str(),
                    outcome = "failed",
                    cause,
                    duration_ms,
                    sentry_event_id,
                    "{operation} failed"
                );
            }
        }
    }
}

use crate::Pace;
use crate::cycle::Progress;
use crate::telemetry::{self, Failure};
use analytics_domain::{Reading, Source, UnixMillis};
use analytics_sources::AiSource;
use analytics_storage::Store;
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::watch;
use tokio::time::MissedTickBehavior;
use tokio_util::sync::CancellationToken;

// Each `pace.read_ai` while the lock is held, reads the AI source and keeps the reading (spec §3.1, §4) on a session of
// its own. A tick without the lock reads nothing, and is progress all the same.
pub async fn read_ai(
    ai: AiSource,
    store: Store,
    pace: Pace,
    held: watch::Receiver<bool>,
    progress: Progress,
    stop: CancellationToken,
) {
    let source = Source::Ai;
    let mut tick = tokio::time::interval(pace.read_ai);
    tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            _ = stop.cancelled() => return,
            _ = tick.tick() => {}
        }
        if !*held.borrow() {
            progress.made();
            continue;
        }
        let started = Instant::now();
        let at = UnixMillis(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |since| since.as_millis() as i64),
        );
        let read = stop
            .run_until_cancelled(async {
                let reading = Reading {
                    source,
                    at,
                    outcome: ai.read(at).await,
                };
                let kept = async {
                    let mut session = store
                        .connect(pace.statement)
                        .await
                        .map_err(|error| (Failure::StoreConnect, error))?;
                    let kept = session.record(&reading).await;
                    session.close().await;
                    kept.map_err(|error| (Failure::StoreRecord, error))
                }
                .await;
                (reading, kept)
            })
            .await;
        let Some((reading, kept)) = read else {
            return;
        };
        let duration_ms = started.elapsed().as_millis() as u64;
        match &reading.outcome {
            Ok(samples) => tracing::info!(
                operation = "source.read",
                product = "analytics",
                door = "poll",
                source = source.as_str(),
                outcome = "ok",
                samples = samples.len() as u64,
                duration_ms,
                "read"
            ),
            Err(cause) => {
                let cause = cause.to_string();
                let sentry_event_id = telemetry::report(Failure::SourceRead(source), &cause);
                tracing::error!(
                    operation = "source.read",
                    product = "analytics",
                    door = "poll",
                    source = source.as_str(),
                    outcome = "failed",
                    cause,
                    stale = kept.as_ref().ok().map(|state| state.stale(at)),
                    duration_ms,
                    sentry_event_id,
                    "failed"
                );
            }
        }
        if let Err((failure, error)) = kept {
            telemetry::report_failure(failure, error.cause());
        }
        progress.made();
    }
}

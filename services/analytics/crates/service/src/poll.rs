use crate::Pace;
use crate::cycle::Progress;
use crate::database::Holding;
use crate::telemetry::{self, Failure};
use analytics_domain::{Cause, Reading, Source, UnixMillis};
use analytics_sources::AiSource;
use analytics_storage::{Recorded, Store};
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use tokio::time::MissedTickBehavior;
use tokio_util::sync::CancellationToken;

// Each `pace.read_ai` while the lock is held, reads the AI source and keeps the reading (spec §3.1, §4) on a session of
// its own, but only while the lock is held still in the term the reading began in (INV-8). A tick without the lock
// reads nothing, and is progress all the same.
pub async fn read_ai(
    ai: AiSource,
    store: Store,
    pace: Pace,
    holding: Holding,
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
        let Some(term) = holding.term() else {
            progress.made();
            continue;
        };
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
                let recorded = async {
                    let mut session = store
                        .connect(pace.statement)
                        .await
                        .map_err(|error| (Failure::StoreConnect, error))?;
                    let recorded = session.record(&reading, || holding.holds(term)).await;
                    session.close().await;
                    recorded.map_err(|error| (Failure::StoreRecord, error))
                }
                .await;
                (reading, recorded)
            })
            .await;
        let Some((reading, recorded)) = read else {
            return;
        };
        let duration_ms = started.elapsed().as_millis() as u64;
        match (&recorded, &reading.outcome) {
            (Ok(Recorded::Dropped), _) => tracing::warn!(
                operation = "source.read",
                product = "analytics",
                door = "poll",
                source = source.as_str(),
                outcome = "dropped",
                cause = "lock_lost",
                duration_ms,
                "dropped"
            ),
            (_, Ok(answer)) if answer.ambiguous.is_empty() => tracing::info!(
                operation = "source.read",
                product = "analytics",
                door = "poll",
                source = source.as_str(),
                outcome = "ok",
                samples = answer.samples.len() as u64,
                duration_ms,
                "read"
            ),
            (_, Ok(answer)) => {
                let cause = Cause::AmbiguousBudget.to_string();
                let sentry_event_id = telemetry::report(Failure::SourceRead(source), &cause);
                let ambiguous: Vec<&str> =
                    answer.ambiguous.iter().map(|pool| pool.as_str()).collect();
                tracing::warn!(
                    operation = "source.read",
                    product = "analytics",
                    door = "poll",
                    source = source.as_str(),
                    outcome = "partial",
                    cause,
                    ambiguous = ambiguous.join(","),
                    samples = answer.samples.len() as u64,
                    duration_ms,
                    sentry_event_id,
                    "partial"
                );
            }
            (_, Err(cause)) => {
                let cause = cause.to_string();
                let sentry_event_id = telemetry::report(Failure::SourceRead(source), &cause);
                let stale = match &recorded {
                    Ok(Recorded::Kept(state)) => Some(state.stale(at)),
                    _ => None,
                };
                tracing::error!(
                    operation = "source.read",
                    product = "analytics",
                    door = "poll",
                    source = source.as_str(),
                    outcome = "failed",
                    cause,
                    stale,
                    duration_ms,
                    sentry_event_id,
                    "failed"
                );
            }
        }
        if let Err((failure, error)) = recorded {
            telemetry::report_failure(failure, error.cause());
        }
        progress.made();
    }
}

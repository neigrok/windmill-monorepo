use crate::cycle::Progress;
use crate::database::{Fenced, Holding};
use crate::send::Wake;
use crate::telemetry::{self, Door, Failure};
use crate::{Pace, unix_now};
use analytics_domain::{Alert, AlertId};
use analytics_storage::{Batch, Store, StoreError};
use analytics_telegram::{Offset, Telegram};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

// The longest the loop goes without progress: loading its offset, one poll, the wait after a failed one, and keeping
// what it took.
pub fn bound(pace: Pace) -> Duration {
    Telegram::POLL_DEADLINE + pace.retry + pace.statement * 3
}

// Long-polls Telegram for the owner's presses while the lock is held (spec §8), from the offset stored at each take of
// the lock. Each poll's acknowledgements commit with the offset past them, on the lock's session, so a press is taken
// once and none is lost; a poll that cannot commit is polled again from the same offset. A failed poll is tried again
// each `pace.retry`.
pub async fn poll(
    telegram: Arc<Telegram>,
    store: Store,
    pace: Pace,
    mut holding: Holding,
    wake: Wake,
    progress: Progress,
    stop: CancellationToken,
) {
    let failed = |failure: Failure, error: StoreError| {
        let operation = failure.as_str();
        let cause = error.cause();
        let sentry_event_id = telemetry::report(failure, cause);
        tracing::error!(
            operation,
            product = "analytics",
            door = Door::Telegram.as_str(),
            outcome = "failed",
            cause,
            sentry_event_id,
            "{operation} failed"
        );
    };
    let rest = async |period| {
        progress.made();
        stop.run_until_cancelled(tokio::time::sleep(period))
            .await
            .is_some()
    };
    loop {
        let Some(term) = holding.term() else {
            progress.made();
            tokio::select! {
                _ = stop.cancelled() => return,
                _ = holding.taken() => {}
                _ = tokio::time::sleep(pace.cycle) => {}
            }
            continue;
        };
        let stored = async {
            let mut session = store
                .connect(pace.statement)
                .await
                .map_err(|error| (Failure::StoreConnect, error))?;
            let stored = session.telegram_offset().await;
            session.close().await;
            stored.map_err(|error| (Failure::StoreRead, error))
        }
        .await;
        let mut offset = match stored {
            Ok(stored) => Offset(stored.unwrap_or(0)),
            Err((failure, error)) => {
                failed(failure, error);
                if !rest(pace.retry).await {
                    return;
                }
                continue;
            }
        };
        while holding.holds(term) {
            progress.made();
            let Some(polled) = stop.run_until_cancelled(telegram.poll(offset)).await else {
                return;
            };
            let Ok(updates) = polled else {
                if !rest(pace.retry).await {
                    return;
                }
                continue;
            };
            if updates.acknowledgements.is_empty() && updates.next == offset {
                continue;
            }
            let started = Instant::now();
            let now = unix_now();
            // Each press judged against the alert as the presses before it in the poll left it.
            let judged = holding
                .fenced(term, pace.statement, async |lock| {
                    let mut pressed: HashMap<AlertId, Alert> = HashMap::new();
                    let mut acknowledged = HashSet::new();
                    let mut outcomes = Vec::new();
                    for acknowledgement in &updates.acknowledgements {
                        let id = acknowledgement.alert;
                        let outcome = match lock.pressed(id, acknowledgement.message.0).await? {
                            None => (id, None, "unknown_alert"),
                            Some((_, None)) => (id, None, "unknown_message"),
                            Some((stored, Some(shown))) => {
                                let alert = pressed.entry(id).or_insert(stored.alert);
                                let outcome = match alert.acknowledge(shown, now) {
                                    true => {
                                        acknowledged.insert(id);
                                        "acknowledged"
                                    }
                                    false if alert.resolved_at.is_some() => "resolved",
                                    false => "covered",
                                };
                                (id, Some((alert.clone(), shown)), outcome)
                            }
                        };
                        outcomes.push(outcome);
                    }
                    let mut batch = Batch::default();
                    for id in &acknowledged {
                        batch.change(*id, &pressed[id]);
                    }
                    batch.offset(updates.next.0);
                    lock.commit(batch).await?;
                    Ok(outcomes)
                })
                .await;
            let outcomes = match judged {
                Fenced::Done(outcomes) => outcomes,
                Fenced::Dropped => break,
                Fenced::Failed(error) => {
                    failed(Failure::StoreRecord, error);
                    if !rest(pace.retry).await {
                        return;
                    }
                    continue;
                }
            };
            offset = updates.next;
            let duration_ms = started.elapsed().as_millis() as u64;
            for (id, alert, outcome) in &outcomes {
                let shown = alert.as_ref().map(|(alert, shown)| (alert, shown.as_str()));
                tracing::info!(
                    operation = "alert.acknowledge",
                    product = "analytics",
                    door = Door::Telegram.as_str(),
                    alert = id.0,
                    rule = shown.map(|(alert, _)| alert.rule.as_str()),
                    metric = shown.map(|(alert, _)| alert.subject.key()),
                    subject = shown.and_then(|(alert, _)| alert.subject.subject()),
                    severity = shown.map(|(_, severity)| severity),
                    outcome,
                    duration_ms,
                    "{outcome}"
                );
            }
            if outcomes
                .iter()
                .any(|(_, _, outcome)| *outcome == "acknowledged")
            {
                wake.wake(Door::Telegram);
            }
        }
    }
}

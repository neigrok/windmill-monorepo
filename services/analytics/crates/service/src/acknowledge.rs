use crate::cycle::Progress;
use crate::database::{Fenced, Holding};
use crate::send::Wake;
use crate::telemetry::{self, Door, Failure, Scope};
use crate::{Pace, unix_now};
use analytics_domain::{Alert, AlertId};
use analytics_storage::{Batch, Store};
use analytics_telegram::{Offset, Telegram};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

// The longest the loop goes without progress, where `fenced` bounds fenced work, the longest of its stretches: a wait of
// at most a cycle; loading its offset on a session of its own; or one poll and keeping what it took.
pub fn bound(pace: Pace, fenced: Duration) -> Duration {
    pace.cycle
        .max(Store::CONNECT_DEADLINE + pace.statement)
        .max(Telegram::POLL_DEADLINE + fenced)
}

// Long-polls Telegram for the owner's presses while the lock is held (spec §8), from the offset stored at each take of
// the lock. Each poll's acknowledgements commit with the offset past them, on the lock's session, so a press is taken
// once and none is lost; a poll that cannot commit is polled again from the same offset. Polls that fail in a row back
// off as sends do, until one succeeds.
pub async fn poll(
    telegram: Arc<Telegram>,
    store: Store,
    pace: Pace,
    holding: Holding,
    wake: Wake,
    progress: Progress,
    stop: CancellationToken,
) {
    // Waits `period` a cycle at most at a time, making progress at each; false once stopped.
    let rest = async |period: Duration| {
        let until = Instant::now() + period;
        loop {
            progress.made();
            let now = Instant::now();
            if now >= until {
                return true;
            }
            let step = (until - now).min(pace.cycle);
            if stop
                .run_until_cancelled(tokio::time::sleep(step))
                .await
                .is_none()
            {
                return false;
            }
        }
    };
    let mut refusals = 0;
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
        let started = Instant::now();
        let stored = async {
            let mut session = store
                .connect(pace.statement)
                .await
                .map_err(|error| (Failure::StoreConnect(Door::Telegram), error))?;
            let stored = session.telegram_offset().await;
            session.close().await;
            stored.map_err(|error| (Failure::StoreRead(Door::Telegram), error))
        }
        .await;
        let mut offset = match stored {
            Ok(stored) => Offset(stored.unwrap_or(0)),
            Err((failure, error)) => {
                telemetry::store_failed(failure, error, "failed", Some("offset"), None, started);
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
            let updates = match polled {
                Ok(updates) => {
                    refusals = 0;
                    updates
                }
                // The poll's own line says which call failed; the sink's refusal is reported like a send's.
                Err(refusal) => {
                    refusals += 1;
                    let backoff = pace.backoff.after(refusals);
                    let cause = refusal.to_string();
                    let sentry_event_id =
                        telemetry::report(Failure::SinkTelegram(Scope::Poll), &cause, &[]);
                    tracing::error!(
                        operation = "sink.telegram",
                        product = "analytics",
                        door = Door::Telegram.as_str(),
                        scope = Scope::Poll.as_str(),
                        cause,
                        backoff_ms = backoff.as_millis() as u64,
                        sentry_event_id,
                        "sink.telegram failed"
                    );
                    if !rest(backoff).await {
                        return;
                    }
                    continue;
                }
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
                        let message = acknowledgement.message.0;
                        let outcome = match lock.pressed(id, message).await? {
                            None => (id, None, "unknown_alert"),
                            Some((_, None)) => (id, None, "unknown_message"),
                            Some((stored, Some(recorded))) => {
                                let current = stored.message == Some(message);
                                let alert = pressed.entry(id).or_insert(stored.alert);
                                let shown = alert.pressed(recorded, current);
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
            let failed = |outcome, error| {
                let failure = Failure::StoreRecord(Door::Telegram);
                telemetry::store_failed(failure, error, outcome, None, None, started);
            };
            let outcomes = match judged {
                Fenced::Done(outcomes) => outcomes,
                Fenced::Dropped => break,
                // Polled again from the same offset: a press that did land is covered the second time.
                Fenced::Failed(error) => {
                    failed("failed", error);
                    if !rest(pace.retry).await {
                        return;
                    }
                    continue;
                }
                // The term ended with it; an acknowledgement that did land is edited in at once.
                Fenced::Unknown(error) => {
                    failed("unknown", error);
                    wake.wake(Door::Telegram);
                    break;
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

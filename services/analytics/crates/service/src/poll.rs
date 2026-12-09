use crate::cycle::Progress;
use crate::database::{Fenced, Holding};
use crate::send::Wake;
use crate::telemetry::{self, Door, Failure};
use crate::{Pace, unix_now};
use analytics_domain::{
    Alert, AlertId, Answer, Cause, Change, Judgement, Reading, Rules, Source, UnixMillis,
};
use analytics_sources::{AiSource, BackendSource};
use analytics_storage::{Batch, Recorded, Store, StoreError};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::time::MissedTickBehavior;
use tokio_util::sync::CancellationToken;

// A source the service reads (spec §3): the AI service's budgets door, or the backend's database, which is read from
// what the service holds of its counts.
pub enum Reader {
    Ai(AiSource),
    Backend(Box<BackendSource>),
}

impl Reader {
    pub fn source(&self) -> Source {
        match self {
            Self::Ai(_) => Source::Ai,
            Self::Backend(_) => Source::Backend,
        }
    }

    pub fn every(&self, pace: Pace) -> Duration {
        match self {
            Self::Ai(_) => pace.read_ai,
            Self::Backend(_) => pace.read_backend,
        }
    }

    // The longest the loop goes without progress: a tick, then a reading that runs to its deadline and keeps what it
    // read in a statement, then the evaluation's load of history, its wait for the lock's session and its commit.
    pub fn bound(&self, pace: Pace) -> Duration {
        let deadline = match self {
            Self::Ai(_) => AiSource::READ_DEADLINE,
            Self::Backend(_) => BackendSource::READ_DEADLINE,
        };
        self.every(pace) + deadline + pace.statement * 4
    }

    // What the source answered at `at`, or why the service's own database left it unread.
    async fn read(
        &self,
        store: &Store,
        pace: Pace,
        at: UnixMillis,
    ) -> Result<Result<Answer, Cause>, (Failure, StoreError)> {
        match self {
            Self::Ai(ai) => Ok(ai.read(at).await),
            Self::Backend(backend) => {
                let mut session = store
                    .connect(pace.statement)
                    .await
                    .map_err(|error| (Failure::StoreConnect, error))?;
                let counted = session.counted().await;
                session.close().await;
                let counted = counted.map_err(|error| (Failure::StoreRead, error))?;
                Ok(backend.read(at, &counted).await)
            }
        }
    }
}

// What judges a source's rules after each reading the store kept, and wakes the sender when an alert opened or changed.
pub struct Judge {
    pub rules: Arc<Rules>,
    pub wake: Wake,
}

// Reads the source as soon as the lock is taken and then each `reader.every(pace)` while it is held, and keeps each
// reading (spec §4) on a session of its own, but only while the lock is held still in the term the reading began in
// (INV-8). After each reading kept, a failed one included, it judges the source's rules (spec §10.1). While the lock is
// not held it reads nothing, and makes progress all the same.
pub async fn read(
    reader: Reader,
    judge: Judge,
    store: Store,
    pace: Pace,
    mut holding: Holding,
    progress: Progress,
    stop: CancellationToken,
) {
    let source = reader.source();
    let every = reader.every(pace);
    // Every failure of the service's own database while reading leaves the reading unkept, and says which.
    let store_failed = |failure: Failure, error: StoreError, started: Instant| {
        let operation = failure.as_str();
        let cause = error.cause();
        let sentry_event_id = telemetry::report(failure, cause);
        tracing::error!(
            operation,
            product = "analytics",
            door = "poll",
            source = source.as_str(),
            outcome = "failed",
            cause,
            duration_ms = started.elapsed().as_millis() as u64,
            sentry_event_id,
            "{operation} failed"
        );
    };
    let mut tick = tokio::time::interval_at(tokio::time::Instant::now() + every, every);
    tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        let Some(term) = holding.term() else {
            progress.made();
            tokio::select! {
                _ = stop.cancelled() => return,
                _ = tick.tick() => {}
                _ = holding.taken() => tick.reset(),
            }
            continue;
        };
        let started = Instant::now();
        let at = unix_now();
        let read = stop
            .run_until_cancelled(async {
                let outcome = reader.read(&store, pace, at).await?;
                let reading = Reading {
                    source,
                    at,
                    outcome,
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
                Ok((reading, recorded))
            })
            .await;
        match read {
            None => return,
            Some(Err((failure, error))) => store_failed(failure, error, started),
            Some(Ok((reading, recorded))) => {
                let duration_ms = started.elapsed().as_millis() as u64;
                // Only the backend counts closed days.
                let days = |days: u64| (source == Source::Backend).then_some(days);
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
                    // The store's failure, below, is the line of a reading it could not keep.
                    (Err(_), Ok(_)) => {}
                    (
                        Ok(Recorded::Kept {
                            samples,
                            days: kept,
                            ..
                        }),
                        Ok(answer),
                    ) if answer.ambiguous.is_empty() => {
                        tracing::info!(
                            operation = "source.read",
                            product = "analytics",
                            door = "poll",
                            source = source.as_str(),
                            outcome = "ok",
                            samples,
                            days = days(*kept),
                            duration_ms,
                            "read"
                        )
                    }
                    (Ok(Recorded::Kept { samples, .. }), Ok(answer)) => {
                        let cause = Cause::AmbiguousBudget.to_string();
                        let sentry_event_id =
                            telemetry::report(Failure::SourceRead(source), &cause);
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
                            samples,
                            duration_ms,
                            sentry_event_id,
                            "partial"
                        );
                    }
                    (_, Err(cause)) => {
                        let cause = cause.to_string();
                        let sentry_event_id =
                            telemetry::report(Failure::SourceRead(source), &cause);
                        let stale = match &recorded {
                            Ok(Recorded::Kept { state, .. }) => Some(state.stale(at)),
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
                match recorded {
                    Err((failure, error)) => store_failed(failure, error, started),
                    // A source with no rule has nothing to judge; one retired leaves its alerts to the sender.
                    Ok(Recorded::Kept { state, .. }) if judge.rules.of(source).next().is_some() => 'judge: {
                        progress.made();
                        let started = Instant::now();
                        let reads = judge.rules.reads(source, at);
                        let history = async {
                            let mut session = store
                                .connect(pace.statement)
                                .await
                                .map_err(|error| (Failure::StoreConnect, error))?;
                            let history = session.history(&reads.metrics, reads.since, at).await;
                            session.close().await;
                            history.map_err(|error| (Failure::StoreRead, error))
                        };
                        // Judged without its history, a count would clear: an evaluation that cannot load it waits for the
                        // next reading.
                        let samples = match stop.run_until_cancelled(history).await {
                            None => return,
                            Some(Err((failure, error))) => {
                                store_failed(failure, error, started);
                                break 'judge;
                            }
                            Some(Ok(samples)) => samples,
                        };
                        let judged = holding
                            .fenced(term, pace.statement, async |lock| {
                                let open: Vec<(AlertId, Alert)> = lock
                                    .open_alerts()
                                    .await?
                                    .into_iter()
                                    .map(|stored| (stored.id, stored.alert))
                                    .collect();
                                let judgement =
                                    Judgement::new(&judge.rules, state, &samples, &open, at);
                                let mut batch = Batch::default();
                                for (id, alert, _) in &judgement.changed {
                                    batch.change(*id, alert);
                                }
                                for (id, alert) in &judgement.retired {
                                    batch.change(*id, alert);
                                }
                                for alert in &judgement.opened {
                                    batch.open(alert.clone());
                                }
                                let opened = lock.commit(batch).await?;
                                Ok((judgement, opened))
                            })
                            .await;
                        let duration_ms = started.elapsed().as_millis() as u64;
                        match judged {
                            Fenced::Done((judgement, opened)) => {
                                tracing::info!(
                                    operation = "rules.evaluate",
                                    product = "analytics",
                                    door = Door::Poll.as_str(),
                                    source = source.as_str(),
                                    outcome = "ok",
                                    judged = judgement.judged,
                                    unknown = judgement.unknown,
                                    duration_ms,
                                    "evaluated"
                                );
                                for (id, alert) in opened.iter().zip(&judgement.opened) {
                                    telemetry::alert_line(Door::Poll, *id, alert, None, None);
                                }
                                for (id, alert, change) in &judgement.changed {
                                    let reason = (*change == Change::Resolved).then_some("clear");
                                    telemetry::alert_line(
                                        Door::Poll,
                                        *id,
                                        alert,
                                        Some(*change),
                                        reason,
                                    );
                                }
                                for (id, alert) in &judgement.retired {
                                    telemetry::alert_line(
                                        Door::Poll,
                                        *id,
                                        alert,
                                        Some(Change::Resolved),
                                        Some("retired"),
                                    );
                                }
                                let sent_for = judgement
                                    .changed
                                    .iter()
                                    .any(|(_, _, change)| *change != Change::Held);
                                if !opened.is_empty() || !judgement.retired.is_empty() || sent_for {
                                    judge.wake.wake(Door::Poll);
                                }
                            }
                            Fenced::Dropped => tracing::warn!(
                                operation = "rules.evaluate",
                                product = "analytics",
                                door = Door::Poll.as_str(),
                                source = source.as_str(),
                                outcome = "dropped",
                                cause = "lock_lost",
                                duration_ms,
                                "dropped"
                            ),
                            Fenced::Failed(error) => {
                                store_failed(Failure::StoreRecord, error, started)
                            }
                        }
                    }
                    Ok(_) => {}
                }
            }
        }
        progress.made();
        tokio::select! {
            _ = stop.cancelled() => return,
            _ = tick.tick() => {}
        }
    }
}

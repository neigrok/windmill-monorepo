use crate::cycle::Progress;
use crate::database::{Fenced, Holding, Term};
use crate::telemetry::{self, Door, Failure};
use crate::{Pace, unix_now};
use analytics_domain::{Alert, AlertId, Change, Message as Kind, Owed, Rules, Sink, State, Unsent};
use analytics_storage::{Batch, Shown, Store, StoreError, Stored};
use analytics_telegram::{Failure as Refusal, Message, MessageId, Sound, Telegram};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use tracing::Instrument;

// Wakes the sender for a pass; the wakes it has not taken yet wait in a short queue, and past it they are not needed.
#[derive(Clone)]
pub struct Wake(mpsc::Sender<Door>);

impl Wake {
    pub fn channel() -> (Self, mpsc::Receiver<Door>) {
        let (wake, wakes) = mpsc::channel(8);
        (Self(wake), wakes)
    }

    pub fn wake(&self, door: Door) {
        let _ = self.0.try_send(door);
    }
}

// Refusals in a row, the instant the next try may be made, and the last refusal's cause.
struct Refused {
    refusals: u32,
    until: Instant,
    cause: String,
}

// The one loop that sends (spec §6.2), so no two passes ever race on an alert. Each pass compares what each alert is with
// what was last sent for it, oldest change first, and sends one message for the difference. A refusal of one message
// backs off that alert alone; a failure of the sink itself ends the pass and backs off every send.
pub struct Sender {
    pub sink: Option<Arc<Telegram>>,
    pub rules: Arc<Rules>,
    pub store: Store,
    pub pace: Pace,
    pub holding: Holding,
}

impl Sender {
    // The longest the loop goes without progress: a wait, then one message's two calls and its load and record.
    pub fn bound(pace: Pace) -> Duration {
        pace.cycle + Telegram::LONGEST_CALL * 2 + pace.statement * 3
    }

    pub async fn run(
        self,
        mut wakes: mpsc::Receiver<Door>,
        progress: Progress,
        stop: CancellationToken,
    ) {
        let sink = match self.sink {
            Some(_) => Sink::Configured { since: unix_now() },
            None => Sink::Unconfigured,
        };
        let mut holding = self.holding.clone();
        let mut retired_in = None;
        let mut sink_refused: Option<Refused> = None;
        let mut alerts_refused: HashMap<AlertId, Refused> = HashMap::new();
        let mut door = Door::Clock;
        loop {
            let Some(term) = holding.term() else {
                progress.made();
                tokio::select! {
                    _ = stop.cancelled() => return,
                    _ = holding.taken() => {}
                    _ = tokio::time::sleep(self.pace.cycle) => {}
                }
                continue;
            };
            if retired_in != Some(term) && self.retire(term).await {
                retired_in = Some(term);
            }
            let next = match stop
                .run_until_cancelled(self.pass(
                    term,
                    sink,
                    door,
                    &mut sink_refused,
                    &mut alerts_refused,
                    &progress,
                ))
                .await
            {
                None => return,
                Some(next) => next,
            };
            progress.made();
            let mut woken = None;
            door = loop {
                let waited = next.min(Instant::now() + self.pace.cycle);
                tokio::select! {
                    _ = stop.cancelled() => return,
                    wake = wakes.recv(), if !wakes.is_closed() => {
                        woken = woken.or(wake);
                        if sink_refused.as_ref().is_none_or(|refused| refused.until <= Instant::now()) {
                            break woken.unwrap_or(Door::Clock);
                        }
                    }
                    _ = tokio::time::sleep_until(waited.into()) => {
                        progress.made();
                        if Instant::now() >= next {
                            break woken.unwrap_or(Door::Clock);
                        }
                    }
                }
            };
        }
    }

    // At each take of the lock, resolves every open alert no rule of the file watches any more, so its resolution is
    // sent like any other; true once done in `term`.
    async fn retire(&self, term: Term) -> bool {
        let now = unix_now();
        let retired = self
            .holding
            .fenced(term, self.pace.statement, async |lock| {
                let open: Vec<(AlertId, Alert)> = lock
                    .open_alerts()
                    .await?
                    .into_iter()
                    .map(|stored| (stored.id, stored.alert))
                    .collect();
                let retired = self.rules.retire(&open, now);
                if !retired.is_empty() {
                    let mut batch = Batch::default();
                    for (id, alert) in &retired {
                        batch.change(*id, alert);
                    }
                    lock.commit(batch).await?;
                }
                Ok(retired)
            })
            .await;
        match retired {
            Fenced::Done(retired) => {
                for (id, alert) in &retired {
                    telemetry::alert_line(
                        Door::Clock,
                        *id,
                        alert,
                        Some(Change::Resolved),
                        Some("retired"),
                    );
                }
                true
            }
            Fenced::Dropped => false,
            Fenced::Failed(error) => {
                store_failed(Failure::StoreRecord, error, Door::Clock);
                false
            }
        }
    }

    // One pass over every alert the sink may still be owed something for; the instant the next pass is due.
    async fn pass(
        &self,
        term: Term,
        sink: Sink,
        door: Door,
        sink_refused: &mut Option<Refused>,
        alerts_refused: &mut HashMap<AlertId, Refused>,
        progress: &Progress,
    ) -> Instant {
        let started = Instant::now();
        let retry = started + self.pace.retry;
        if let Some(refused) = sink_refused
            .as_ref()
            .filter(|refused| refused.until > started)
        {
            return refused.until;
        }
        let loaded = async {
            let mut session = self
                .store
                .connect(self.pace.statement)
                .await
                .map_err(|error| (Failure::StoreConnect, error))?;
            let unfinished = session.unfinished().await;
            session.close().await;
            unfinished.map_err(|error| (Failure::StoreRead, error))
        }
        .await;
        let mut alerts = match loaded {
            Ok(alerts) => alerts,
            Err((failure, error)) => {
                store_failed(failure, error, door);
                return retry;
            }
        };
        let now = unix_now();
        let mut waiting: Vec<Owed> = Vec::new();
        let mut ended = false;
        for stored in &mut alerts {
            let Some(owed) = stored.alert.owed(sink, now) else {
                continue;
            };
            let backing_off = alerts_refused
                .get(&stored.id)
                .is_some_and(|refused| refused.until > Instant::now());
            if ended || backing_off {
                waiting.push(owed);
                continue;
            }
            let delivered = match (owed.message, &self.sink) {
                (Some(kind), Some(telegram)) => {
                    let span = tracing::info_span!(
                        "sink",
                        door = door.as_str(),
                        kind = kind.as_str(),
                        severity = owed.record.severity.as_str()
                    );
                    deliver(telegram, stored, kind, now).instrument(span).await
                }
                // Spared rather than sent: a resolution that came while nothing could be sent (spec §6.2).
                _ => {
                    tracing::info!(
                        operation = "sink.send",
                        product = "analytics",
                        door = door.as_str(),
                        outcome = "spared",
                        kind = "resolution",
                        severity = owed.record.severity.as_str(),
                        "spared"
                    );
                    Ok(None)
                }
            };
            let shown = match delivered {
                Ok(shown) => shown,
                Err(refusal) => {
                    ended = refusal.stops_sending();
                    let fresh = Refused {
                        refusals: 0,
                        until: started,
                        cause: String::new(),
                    };
                    let (scope, refused) = match ended {
                        true => ("sink", sink_refused.get_or_insert(fresh)),
                        false => ("message", alerts_refused.entry(stored.id).or_insert(fresh)),
                    };
                    refused.refusals = refused.refusals.saturating_add(1);
                    let backoff = self.pace.backoff.after(refused.refusals);
                    refused.until = Instant::now() + backoff;
                    refused.cause = refusal.to_string();
                    let cause = refused.cause.as_str();
                    let sentry_event_id = telemetry::report(Failure::SinkTelegram, cause);
                    tracing::error!(
                        operation = "sink.telegram",
                        product = "analytics",
                        door = door.as_str(),
                        scope,
                        cause,
                        backoff_ms = backoff.as_millis() as u64,
                        sentry_event_id,
                        "sink.telegram failed"
                    );
                    waiting.push(owed);
                    progress.made();
                    continue;
                }
            };
            let id = stored.id;
            let recorded = self
                .holding
                .fenced(term, self.pace.statement, async |lock| {
                    let mut batch = Batch::default();
                    batch.deliver(id, owed.record, shown);
                    lock.commit(batch).await
                })
                .await;
            progress.made();
            match recorded {
                Fenced::Done(_) => {
                    stored.alert.delivered(owed.record);
                    alerts_refused.remove(&id);
                    *sink_refused = None;
                }
                Fenced::Dropped => return retry,
                Fenced::Failed(error) => {
                    store_failed(Failure::StoreRecord, error, door);
                    return retry;
                }
            }
        }
        if let Some(unsent) = Unsent::of(&waiting, unix_now(), self.pace.unsent_after) {
            let cause = sink_refused
                .as_ref()
                .or_else(|| alerts_refused.values().max_by_key(|refused| refused.until))
                .map_or("none", |refused| refused.cause.as_str());
            let sentry_event_id = telemetry::report(Failure::SinkUnsent, cause);
            tracing::warn!(
                operation = "sink.unsent",
                product = "analytics",
                door = door.as_str(),
                unsent = unsent.count,
                oldest_s = unsent.waited.as_secs(),
                cause,
                sentry_event_id,
                "changes wait unsent"
            );
        }
        // The next pass is due at the earliest repeat, refusal's end or cycle.
        let after = |at: analytics_domain::UnixMillis| {
            Instant::now()
                + Duration::from_millis(u64::try_from(at.0.saturating_sub(now.0)).unwrap_or(0))
        };
        let repeat = alerts
            .iter()
            .filter_map(|stored| stored.alert.sent?.repeat_at)
            .min()
            .map(after);
        let refusal = sink_refused
            .iter()
            .chain(alerts_refused.values())
            .map(|refused| refused.until)
            .min();
        [repeat, refusal]
            .into_iter()
            .flatten()
            .fold(Instant::now() + self.pace.cycle, Instant::min)
    }
}

// Gives the sink the one message an alert is owed: a new one, an escalation or a repeat; an edit of the message last sent,
// sent as a new one when that is gone; a resolution's edit, skipped when its message is gone, and its quiet message; or a
// collapse's quiet message alone. What the sink now shows for the alert's button, when it shows anything new.
async fn deliver(
    telegram: &Telegram,
    stored: &Stored,
    kind: Kind,
    now: analytics_domain::UnixMillis,
) -> Result<Option<Shown>, Refusal> {
    let alert = &stored.alert;
    let shown = |message: MessageId| {
        Some(Shown {
            message: message.0,
            severity: alert.severity(),
            button: alert.state() == State::Open,
        })
    };
    let message = Message::alert(stored.id, alert, kind, now);
    match kind {
        Kind::New { .. } | Kind::Escalation | Kind::Repeat => {
            let sound = if kind.sound() { Sound::On } else { Sound::Off };
            Ok(shown(telegram.send(&message, sound).await?))
        }
        Kind::Edit => {
            if let Some(id) = stored.message.map(MessageId) {
                match telegram.edit(id, &message).await {
                    Ok(()) => return Ok(shown(id)),
                    Err(Refusal::MessageGone) => {}
                    Err(refusal) => return Err(refusal),
                }
            }
            Ok(shown(telegram.send(&message, Sound::Off).await?))
        }
        Kind::Resolution | Kind::Collapsed => {
            if let (Kind::Resolution, Some(id)) = (kind, stored.message.map(MessageId)) {
                match telegram.edit(id, &message).await {
                    Ok(()) | Err(Refusal::MessageGone) => {}
                    Err(refusal) => return Err(refusal),
                }
            }
            telegram
                .send(&Message::resolution(alert, now), Sound::Off)
                .await?;
            Ok(None)
        }
    }
}

// A failure of the service's own database while sending: what was not recorded is sent again (INV-5).
fn store_failed(failure: Failure, error: StoreError, door: Door) {
    let operation = failure.as_str();
    let cause = error.cause();
    let sentry_event_id = telemetry::report(failure, cause);
    tracing::error!(
        operation,
        product = "analytics",
        door = door.as_str(),
        outcome = "failed",
        cause,
        sentry_event_id,
        "{operation} failed"
    );
}

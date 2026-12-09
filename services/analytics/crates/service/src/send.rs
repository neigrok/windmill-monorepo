use crate::cycle::Progress;
use crate::database::{Fenced, Holding, Term};
use crate::telemetry::{self, Door, Failure, Scope};
use crate::{Pace, unix_now};
use analytics_domain::{
    Alert, AlertId, Change, Message as Kind, Owed, Rules, Severity, Sink, State, UnixMillis, Unsent,
};
use analytics_storage::{Batch, Shown, Store, Stored};
use analytics_telegram::{Edit, Failure as Refusal, Message, MessageId, Sound, Telegram};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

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
    // The longest the loop goes without progress, where `fenced` bounds fenced work: a wait of at most a cycle; at a take
    // of the lock, retiring alerts no rule watches; then a pass's load on a session of its own, and its first message's
    // two calls and its record.
    pub fn bound(pace: Pace, fenced: Duration) -> Duration {
        pace.cycle
            + fenced * 2
            + Store::CONNECT_DEADLINE
            + pace.statement
            + Telegram::LONGEST_CALL * 2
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
        let holding = self.holding.clone();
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
        let started = Instant::now();
        let now = unix_now();
        let retired = self
            .holding
            .fenced(term, self.pace.statement, async |lock| {
                let open = lock.open_alerts().await?;
                let alerts: Vec<(AlertId, Alert)> = open
                    .stored
                    .into_iter()
                    .map(|stored| (stored.id, stored.alert))
                    .collect();
                let retired = self.rules.retire(&alerts, now);
                if !retired.is_empty() {
                    let mut batch = Batch::default();
                    for (id, alert) in &retired {
                        batch.change(*id, alert);
                    }
                    lock.commit(batch).await?;
                }
                Ok((retired, open.undecodable))
            })
            .await;
        let failed = |outcome, error| {
            telemetry::store_failed(
                Failure::StoreRecord(Door::Clock),
                error,
                outcome,
                None,
                None,
                started,
            );
        };
        match retired {
            Fenced::Done((retired, undecodable)) => {
                telemetry::undecodable(Door::Clock, undecodable);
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
                failed("failed", error);
                false
            }
            Fenced::Unknown(error) => {
                failed("unknown", error);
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
                .map_err(|error| (Failure::StoreConnect(door), error))?;
            let unfinished = session.unfinished().await;
            session.close().await;
            unfinished.map_err(|error| (Failure::StoreRead(door), error))
        }
        .await;
        let mut alerts = match loaded {
            Ok(alerts) => alerts,
            Err((failure, error)) => {
                telemetry::store_failed(failure, error, "failed", Some("alerts"), None, started);
                return retry;
            }
        };
        telemetry::undecodable(door, alerts.undecodable);
        let now = unix_now();
        let mut waiting: Vec<Owed> = Vec::new();
        let mut owed_to: HashSet<AlertId> = HashSet::new();
        let mut ended = false;
        for stored in &mut alerts.stored {
            let Some(owed) = stored.alert.owed(sink, now) else {
                continue;
            };
            owed_to.insert(stored.id);
            let backing_off = alerts_refused
                .get(&stored.id)
                .is_some_and(|refused| refused.until > Instant::now());
            if ended || backing_off {
                waiting.push(owed);
                continue;
            }
            let delivery = Delivery {
                door,
                id: stored.id,
                kind: owed.message.unwrap_or(Kind::Resolution),
                severity: owed.record.severity,
            };
            let delivered = match (owed.message, &self.sink) {
                (Some(_), Some(telegram)) => delivery.deliver(telegram, stored, now).await,
                // Spared rather than sent: a resolution that came while nothing could be sent (spec §6.2).
                _ => {
                    delivery.line("sink.send", false, Ok("spared"), Instant::now());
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
                        true => (Scope::Sink, sink_refused.get_or_insert(fresh)),
                        false => (
                            Scope::Message,
                            alerts_refused.entry(stored.id).or_insert(fresh),
                        ),
                    };
                    refused.refusals = refused.refusals.saturating_add(1);
                    let backoff = self.pace.backoff.after(refused.refusals);
                    refused.until = Instant::now() + backoff;
                    refused.cause = refusal.to_string();
                    let cause = refused.cause.as_str();
                    let sentry_event_id =
                        telemetry::report(Failure::SinkTelegram(scope), cause, &[]);
                    tracing::error!(
                        operation = "sink.telegram",
                        product = "analytics",
                        door = door.as_str(),
                        scope = scope.as_str(),
                        alert = delivery.id.0,
                        kind = delivery.kind.as_str(),
                        severity = delivery.severity.as_str(),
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
            let recording = Instant::now();
            let recorded = self
                .holding
                .fenced(term, self.pace.statement, async |lock| {
                    let mut batch = Batch::default();
                    batch.deliver(delivery.id, owed.record, shown);
                    lock.commit(batch).await
                })
                .await;
            progress.made();
            let failed = |outcome, error| {
                telemetry::store_failed(
                    Failure::StoreRecord(door),
                    error,
                    outcome,
                    None,
                    None,
                    recording,
                );
            };
            match recorded {
                Fenced::Done(_) => {
                    stored.alert.delivered(owed.record);
                    alerts_refused.remove(&delivery.id);
                    *sink_refused = None;
                }
                Fenced::Dropped => {
                    delivery.dropped(recording);
                    return retry;
                }
                Fenced::Failed(error) => {
                    failed("failed", error);
                    return retry;
                }
                Fenced::Unknown(error) => {
                    failed("unknown", error);
                    return retry;
                }
            }
        }
        // A refusal of an alert that is not owed anything any more, or no longer unfinished, holds nothing back.
        alerts_refused.retain(|id, _| owed_to.contains(id));
        if let Some(unsent) = Unsent::of(&waiting, unix_now(), self.pace.unsent_after) {
            let cause = sink_refused
                .as_ref()
                .or_else(|| alerts_refused.values().max_by_key(|refused| refused.until))
                .map_or("none", |refused| refused.cause.as_str());
            let sentry_event_id = telemetry::report(Failure::SinkUnsent, cause, &[]);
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
        // The next pass is due at the earliest instant still ahead of this one: the end of the sink's backoff or of an
        // owed alert's, an alert's next message due by the clock, or the cycle. One already past is never waited for, so
        // the loop never turns without a wait.
        let (instant, unix) = (Instant::now(), unix_now());
        let ahead = |at: UnixMillis| {
            u64::try_from(at.0.saturating_sub(unix.0))
                .ok()
                .filter(|millis| *millis > 0)
                .map(|millis| instant + Duration::from_millis(millis))
        };
        let backoffs = sink_refused
            .iter()
            .chain(alerts_refused.values())
            .map(|refused| refused.until)
            .filter(|until| *until > started);
        let due = alerts
            .stored
            .iter()
            .filter_map(|stored| stored.alert.next_due(sink))
            .filter_map(ahead);
        backoffs
            .chain(due)
            .fold(instant + self.pace.cycle, Instant::min)
    }
}

// One message the sender gives the sink for an alert, which each line of its calls names (spec §11).
struct Delivery {
    door: Door,
    id: AlertId,
    kind: Kind,
    severity: Severity,
}

impl Delivery {
    // Gives the sink the one message an alert is owed: a new one, an escalation or a repeat; an edit of the message last
    // sent, sent as a new one when that is gone; a resolution's edit, skipped when its message is gone or refused for
    // that message alone, and its quiet message; or a collapse's quiet message alone. What the sink now shows for the
    // alert's button, when it shows anything new.
    async fn deliver(
        &self,
        telegram: &Telegram,
        stored: &Stored,
        now: UnixMillis,
    ) -> Result<Option<Shown>, Refusal> {
        let alert = &stored.alert;
        let shown = |message: MessageId| {
            Some(Shown {
                message: message.0,
                severity: alert.severity(),
                button: alert.state() == State::Open,
            })
        };
        let message = Message::alert(stored.id, alert, self.kind, now);
        match self.kind {
            Kind::New { .. } | Kind::Escalation | Kind::Repeat => {
                let sound = if self.kind.sound() {
                    Sound::On
                } else {
                    Sound::Off
                };
                Ok(shown(self.send(telegram, &message, sound).await?))
            }
            Kind::Edit => {
                if let Some(id) = stored.message.map(MessageId) {
                    match self.edit(telegram, id, &message).await {
                        Ok(_) => return Ok(shown(id)),
                        Err(Refusal::MessageGone) => {}
                        Err(refusal) => return Err(refusal),
                    }
                }
                Ok(shown(self.send(telegram, &message, Sound::Off).await?))
            }
            Kind::Resolution | Kind::Collapsed => {
                if let (Kind::Resolution, Some(id)) = (self.kind, stored.message.map(MessageId)) {
                    match self.edit(telegram, id, &message).await {
                        Err(refusal) if refusal.stops_sending() => return Err(refusal),
                        Ok(_) | Err(_) => {}
                    }
                }
                let resolution = Message::resolution(alert, now);
                self.send(telegram, &resolution, Sound::Off).await?;
                Ok(None)
            }
        }
    }

    async fn send(
        &self,
        telegram: &Telegram,
        message: &Message,
        sound: Sound,
    ) -> Result<MessageId, Refusal> {
        let started = Instant::now();
        let sent = telegram.send(message, sound).await;
        let outcome = sent.as_ref().map(|_| "sent");
        self.line("sink.send", sound == Sound::On, outcome, started);
        sent
    }

    async fn edit(
        &self,
        telegram: &Telegram,
        id: MessageId,
        message: &Message,
    ) -> Result<Edit, Refusal> {
        let started = Instant::now();
        let edited = telegram.edit(id, message).await;
        let outcome = edited.as_ref().map(|edit| edit.as_str());
        self.line("sink.edit", false, outcome, started);
        edited
    }

    // The line of one call to the sink, or of a resolution spared: what came of it, and how long it took.
    fn line(
        &self,
        operation: &'static str,
        loud: bool,
        outcome: Result<&'static str, &Refusal>,
        started: Instant,
    ) {
        let (door, alert) = (self.door.as_str(), self.id.0);
        let (kind, severity) = (self.kind.as_str(), self.severity.as_str());
        let duration_ms = started.elapsed().as_millis() as u64;
        match outcome {
            Ok(outcome) => tracing::info!(
                operation,
                product = "analytics",
                door,
                alert,
                kind,
                severity,
                loud,
                outcome,
                duration_ms,
                "{outcome}"
            ),
            Err(refusal) => tracing::warn!(
                operation,
                product = "analytics",
                door,
                alert,
                kind,
                severity,
                loud,
                outcome = "failed",
                cause = refusal.to_string(),
                duration_ms,
                "failed"
            ),
        }
    }

    // The sink took the message, but the lock was lost before its record committed: the next holder sends it again
    // (INV-5).
    fn dropped(&self, started: Instant) {
        let operation = match self.kind {
            Kind::Edit => "sink.edit",
            _ => "sink.send",
        };
        tracing::warn!(
            operation,
            product = "analytics",
            door = self.door.as_str(),
            alert = self.id.0,
            kind = self.kind.as_str(),
            severity = self.severity.as_str(),
            loud = self.kind.sound(),
            outcome = "dropped",
            cause = "lock_lost",
            duration_ms = started.elapsed().as_millis() as u64,
            "dropped"
        );
    }
}

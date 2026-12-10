use crate::cycle::Progress;
use crate::database::{Fenced, Holding, Term};
use crate::telemetry::{self, Door, Failure, Scope};
use crate::{Pace, unix_now};
use analytics_domain::{
    Alert, AlertId, Backoff, Change, Day, Message as Kind, Owed, Rules, Severity, Sink, State,
    UnixMillis, Unsent,
};
use analytics_storage::{Batch, ReportDelivery, ReportId, Reports, Shown, Store, Stored};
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

impl Refused {
    fn none() -> Self {
        Self {
            refusals: 0,
            until: Instant::now(),
            cause: String::new(),
        }
    }

    // One more refusal in a row, for `cause`: the next try waits by `backoff`'s schedule, which is returned.
    fn again(&mut self, backoff: Backoff, cause: &str) -> Duration {
        self.refusals = self.refusals.saturating_add(1);
        let wait = backoff.after(self.refusals);
        self.until = Instant::now() + wait;
        cause.clone_into(&mut self.cause);
        wait
    }
}

// What a message is for, so a refusal of that message alone, or a record of it that did not land, backs off only what it
// is for.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum About {
    Chat,
    Alert(AlertId),
    Report(ReportId),
}

// The refusals still backing off a send: the sink's, which hold back every message, and each message's own.
#[derive(Default)]
struct Refusals {
    sink: Option<Refused>,
    messages: HashMap<About, Refused>,
}

// Whether the sink's chat was told that the service writes to it (spec §8), as a read in this term found it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Chat {
    Told,
    Untold,
}

// The one loop that sends (spec §6.2), so no two passes ever race on an alert. Each pass tells a chat read as not yet
// told that the service writes to it, ahead of any alert, then compares what each alert is with what was last sent for
// it, oldest change first, and sends one message for the difference; then each report's parts the sink has not taken,
// quietly and with no button. A refusal of one message, or a record of it that did not land, backs off what it is for
// alone; a failure of the sink itself ends the pass and backs off every send.
pub struct Sender {
    pub sink: Option<Arc<Telegram>>,
    pub rules: Arc<Rules>,
    pub store: Store,
    pub pace: Pace,
    pub holding: Holding,
}

impl Sender {
    // The longest the loop goes without progress, where `fenced` bounds fenced work: a wait of at most a cycle; at a
    // take of the lock, retiring alerts no rule watches, then reading whether the chat was told; then a pass's loads of
    // alerts and of reports on a session of its own, and its first message's two calls and its record.
    pub fn bound(pace: Pace, fenced: Duration) -> Duration {
        pace.cycle
            + fenced * 3
            + Store::CONNECT_DEADLINE
            + pace.statement * 2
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
        let mut read_in = None;
        let mut chat: Option<Chat> = None;
        let mut refusals = Refusals::default();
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
            // Until a read in this term succeeds, nothing is known of the chat: what an earlier term read may be stale.
            if read_in != Some(term) {
                chat = self.told(term).await;
                read_in = chat.map(|_| term);
            }
            let next = match stop
                .run_until_cancelled(self.pass(
                    term,
                    sink,
                    door,
                    &mut chat,
                    &mut refusals,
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
                        if refusals.sink.as_ref().is_none_or(|refused| refused.until <= Instant::now()) {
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
                telemetry::undecodable(Door::Clock, "alerts", undecodable);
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

    // After the take's retirement, so a read that fails never holds it back, reads on the lock's session whether the
    // sink's chat was told that the service writes to it. Nothing, with the sink unset or once the read fails, which is
    // said as a load of `told` and tried again at the loop's next turn.
    async fn told(&self, term: Term) -> Option<Chat> {
        let telegram = self.sink.as_ref()?;
        let started = Instant::now();
        let told = self
            .holding
            .fenced(term, self.pace.statement, async |lock| {
                lock.told(telegram.chat_digest()).await
            })
            .await;
        match told {
            Fenced::Done(true) => Some(Chat::Told),
            Fenced::Done(false) => Some(Chat::Untold),
            Fenced::Dropped => None,
            Fenced::Failed(error) | Fenced::Unknown(error) => {
                telemetry::store_failed(
                    Failure::StoreRead(Door::Clock),
                    error,
                    "failed",
                    Some("told"),
                    None,
                    started,
                );
                None
            }
        }
    }

    // One pass over every message the sink may still be owed; the instant the next pass is due.
    async fn pass(
        &self,
        term: Term,
        sink: Sink,
        door: Door,
        chat: &mut Option<Chat>,
        refusals: &mut Refusals,
        progress: &Progress,
    ) -> Instant {
        let started = Instant::now();
        let retry = started + self.pace.retry;
        if let Some(refused) = refusals
            .sink
            .as_ref()
            .filter(|refused| refused.until > started)
        {
            return refused.until;
        }
        let mut session = match self.store.connect(self.pace.statement).await {
            Ok(session) => session,
            Err(error) => {
                let failure = Failure::StoreConnect(door);
                telemetry::store_failed(failure, error, "failed", None, None, started);
                return retry;
            }
        };
        let mut alerts = match session.unfinished().await {
            Ok(alerts) => alerts,
            Err(error) => {
                session.close().await;
                let failure = Failure::StoreRead(door);
                telemetry::store_failed(failure, error, "failed", Some("alerts"), None, started);
                return retry;
            }
        };
        // Reports load after alerts and hold none back: a pass that cannot read them sends none, and tries them again a
        // retry's wait later, their refusals kept.
        let reports = session.unfinished_reports().await;
        session.close().await;
        let (reports, reports_read) = match reports {
            Ok(reports) => (reports, true),
            Err(error) => {
                let failure = Failure::StoreRead(door);
                telemetry::store_failed(failure, error, "failed", Some("reports"), None, started);
                (Reports::default(), false)
            }
        };
        telemetry::undecodable(door, "alerts", alerts.undecodable);
        telemetry::undecodable(door, "reports", reports.undecodable.len());
        let now = unix_now();
        let mut waiting: Vec<UnixMillis> = Vec::new();
        let mut owed_to: HashSet<About> = HashSet::new();
        let mut ended = false;
        // A chat read as not told is told ahead of any alert. While its message backs off alone, or no read in this
        // term has succeeded, alerts go first, and the chat is told once its backoff ends or a read finds it not told.
        let connected = match (&self.sink, sink, *chat) {
            (Some(telegram), Sink::Configured { since }, Some(Chat::Untold)) => {
                Some(Letter::Connected { telegram, since })
            }
            _ => None,
        };
        let alerts_owed = alerts.stored.iter_mut().filter_map(|stored| {
            let owed = stored.alert.owed(sink, now)?;
            Some(Letter::Alert { stored, owed })
        });
        // A report is owed each part the sink has not taken, in order, after every alert; a crash between a part and its
        // record sends that part again, and one whose parts a later build renders fewer of sends its last again. While the
        // sink is not configured it is spared, and one this build cannot read is never sent.
        let mut reports_owed: Vec<Letter> = reports
            .undecodable
            .iter()
            .map(|&(id, period)| Letter::Report {
                id,
                period,
                part: Part::Undecodable,
            })
            .collect();
        for stored in &reports.stored {
            let (id, period) = (stored.id, stored.report.period);
            let (Some(telegram), Sink::Configured { since }) = (&self.sink, sink) else {
                reports_owed.push(Letter::Report {
                    id,
                    period,
                    part: Part::Spared,
                });
                continue;
            };
            let parts = Message::report(&stored.report);
            let of = parts.len();
            let since = since.max(stored.report.built_at);
            let unsent = parts
                .into_iter()
                .enumerate()
                .skip(stored.parts_sent.min(of.saturating_sub(1)));
            reports_owed.extend(unsent.map(|(index, message)| Letter::Report {
                id,
                period,
                part: Part::Send {
                    telegram,
                    index,
                    of,
                    message,
                    since,
                },
            }));
        }
        for letter in connected.into_iter().chain(alerts_owed).chain(reports_owed) {
            let delivery = Delivery {
                door,
                named: letter.named(),
            };
            owed_to.insert(delivery.about());
            let backing_off = refusals
                .messages
                .get(&delivery.about())
                .is_some_and(|refused| refused.until > Instant::now());
            if ended || backing_off {
                waiting.extend(letter.waits());
                continue;
            }
            let delivered = match (&letter, &self.sink) {
                (Letter::Connected { telegram, .. }, _) => delivery
                    .send(telegram, &Message::connected(), Sound::Off)
                    .await
                    .map(|_| None),
                (
                    Letter::Alert {
                        stored,
                        owed:
                            Owed {
                                message: Some(kind),
                                ..
                            },
                    },
                    Some(telegram),
                ) => delivery.deliver(telegram, stored, *kind, now).await,
                // Spared rather than sent: a resolution that came while nothing could be sent (spec §6.2).
                (Letter::Alert { .. }, _)
                | (
                    Letter::Report {
                        part: Part::Spared, ..
                    },
                    _,
                ) => {
                    delivery.line("sink.send", false, Ok("spared"), Instant::now());
                    Ok(None)
                }
                (
                    Letter::Report {
                        part: Part::Undecodable,
                        ..
                    },
                    _,
                ) => {
                    delivery.line("sink.send", false, Ok("undecodable"), Instant::now());
                    Ok(None)
                }
                (
                    Letter::Report {
                        part:
                            Part::Send {
                                telegram, message, ..
                            },
                        ..
                    },
                    _,
                ) => delivery
                    .send(telegram, message, Sound::Off)
                    .await
                    .map(|_| None),
            };
            let shown = match delivered {
                Ok(shown) => shown,
                Err(refusal) => {
                    ended = refusal.stops_sending();
                    let (scope, refused) = match ended {
                        true => (Scope::Sink, refusals.sink.get_or_insert_with(Refused::none)),
                        false => (
                            Scope::Message,
                            refusals
                                .messages
                                .entry(delivery.about())
                                .or_insert_with(Refused::none),
                        ),
                    };
                    let cause = refusal.to_string();
                    let backoff = refused.again(self.pace.backoff, &cause);
                    let cause = cause.as_str();
                    let sentry_event_id =
                        telemetry::report(Failure::SinkTelegram(scope), cause, &[]);
                    let said = delivery.said();
                    tracing::error!(
                        operation = "sink.telegram",
                        product = "analytics",
                        door = door.as_str(),
                        scope = scope.as_str(),
                        alert = said.alert,
                        kind = said.kind,
                        severity = said.severity,
                        period = said.period.as_deref(),
                        part = said.part,
                        cause,
                        backoff_ms = backoff.as_millis() as u64,
                        sentry_event_id,
                        "sink.telegram failed"
                    );
                    waiting.extend(letter.waits());
                    progress.made();
                    continue;
                }
            };
            let recording = Instant::now();
            let mut batch = Batch::default();
            match &letter {
                Letter::Connected { telegram, .. } => {
                    batch.connected(telegram.chat_digest(), unix_now())
                }
                Letter::Alert { stored, owed } => batch.deliver(stored.id, owed.record, shown),
                Letter::Report { id, part, .. } => {
                    let delivery = match part {
                        Part::Send { index, of, .. } => ReportDelivery::Part {
                            sent: index + 1,
                            whole: index + 1 == *of,
                        },
                        Part::Spared => ReportDelivery::Spared,
                        Part::Undecodable => ReportDelivery::Undecodable,
                    };
                    batch.report(*id, delivery, unix_now())
                }
            }
            let recorded = self
                .holding
                .fenced(term, self.pace.statement, async |lock| {
                    lock.commit(batch).await
                })
                .await;
            progress.made();
            let (outcome, error) = match recorded {
                Fenced::Done(_) => {
                    match letter {
                        Letter::Connected { .. } => *chat = Some(Chat::Told),
                        Letter::Alert { stored, owed } => stored.alert.delivered(owed.record),
                        Letter::Report { .. } => {}
                    }
                    refusals.messages.remove(&delivery.about());
                    refusals.sink = None;
                    continue;
                }
                Fenced::Dropped => {
                    delivery.dropped(recording);
                    return retry;
                }
                Fenced::Failed(error) => ("failed", error),
                Fenced::Unknown(error) => ("unknown", error),
            };
            let failure = Failure::StoreRecord(door);
            telemetry::store_failed(failure, error, outcome, None, None, recording);
            // The sink took a message whose record did not land, so it is owed again: it backs off as a refusal of it
            // alone does, and is not given again at every retry while the record keeps failing.
            refusals
                .messages
                .entry(delivery.about())
                .or_insert_with(Refused::none)
                .again(self.pace.backoff, error.cause());
            return retry;
        }
        // A refusal of what is not owed anything any more, or no longer unfinished, holds nothing back; one of a report
        // holds while reports were not read.
        refusals.messages.retain(|about, _| {
            owed_to.contains(about) || (!reports_read && matches!(about, About::Report(_)))
        });
        if let Some(unsent) = Unsent::of(&waiting, unix_now(), self.pace.unsent_after) {
            let cause = refusals
                .sink
                .as_ref()
                .or_else(|| {
                    refusals
                        .messages
                        .values()
                        .max_by_key(|refused| refused.until)
                })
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
                "messages wait unsent"
            );
        }
        // The next pass is due at the earliest instant still ahead of this one: the end of the sink's backoff or of an
        // owed message's, an alert's next message due by the clock, or the cycle. One already past is never waited for,
        // so the loop never turns without a wait.
        let (instant, unix) = (Instant::now(), unix_now());
        let ahead = |at: UnixMillis| {
            u64::try_from(at.0.saturating_sub(unix.0))
                .ok()
                .filter(|millis| *millis > 0)
                .map(|millis| instant + Duration::from_millis(millis))
        };
        let backoffs = refusals
            .sink
            .iter()
            .chain(refusals.messages.values())
            .map(|refused| refused.until)
            .filter(|until| *until > started);
        let due = alerts
            .stored
            .iter()
            .filter_map(|stored| stored.alert.next_due(sink))
            .filter_map(ahead);
        let reread = (!reports_read).then_some(instant + self.pace.retry);
        backoffs
            .chain(due)
            .chain(reread)
            .fold(instant + self.pace.cycle, Instant::min)
    }
}

// One message a pass owes the sink: the one that tells a chat not yet told that the service writes to it, the one an
// alert is owed with the record to keep once the sink takes it, or a report's.
enum Letter<'a> {
    Connected {
        telegram: &'a Telegram,
        since: UnixMillis,
    },
    Alert {
        stored: &'a mut Stored,
        owed: Owed,
    },
    Report {
        id: ReportId,
        period: Day,
        part: Part<'a>,
    },
}

// What a report is owed: one of its parts, the `index`th of `of`, for the sink that is configured, waiting since the
// report was built or the sink was configured; nothing, spared while the sink is not configured; or nothing ever,
// undecodable.
enum Part<'a> {
    Send {
        telegram: &'a Telegram,
        index: usize,
        of: usize,
        message: Message,
        since: UnixMillis,
    },
    Spared,
    Undecodable,
}

impl Letter<'_> {
    fn named(&self) -> Named {
        match self {
            Letter::Connected { .. } => Named::Connected,
            Letter::Alert { stored, owed } => Named::Alert {
                id: stored.id,
                kind: owed.message.unwrap_or(Kind::Resolution),
                severity: owed.record.severity,
            },
            Letter::Report { id, period, part } => Named::Report {
                id: *id,
                period: *period,
                part: match part {
                    Part::Send { index, .. } => Some(*index),
                    Part::Spared | Part::Undecodable => None,
                },
            },
        }
    }

    // Since when its message waits on the sink, the chat's since the sink was configured; one with no message waits on
    // nothing.
    fn waits(&self) -> Option<UnixMillis> {
        match self {
            Letter::Connected { since, .. } => Some(*since),
            Letter::Alert { owed, .. } => owed.waits(),
            Letter::Report {
                part: Part::Send { since, .. },
                ..
            } => Some(*since),
            Letter::Report { .. } => None,
        }
    }
}

// What a message the sender gives the sink is, as each line of its calls names it (spec §11): the connected message; an
// alert's, with the kind of message it is owed and the severity its record keeps; or a report's part, by its period.
#[derive(Clone, Copy)]
enum Named {
    Connected,
    Alert {
        id: AlertId,
        kind: Kind,
        severity: Severity,
    },
    Report {
        id: ReportId,
        period: Day,
        part: Option<usize>,
    },
}

// The fields a line of a call to the sink names: the alert, the kind, the severity, a report's period and its part from 1.
struct Said {
    alert: Option<u64>,
    kind: &'static str,
    severity: Option<&'static str>,
    period: Option<String>,
    part: Option<u64>,
}

// One message the sender gives the sink, and the door that woke the pass giving it.
struct Delivery {
    door: Door,
    named: Named,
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
        kind: Kind,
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
        let message = Message::alert(stored.id, alert, kind, now);
        match kind {
            Kind::New { .. } | Kind::Escalation | Kind::Repeat => {
                let sound = if kind.sound() { Sound::On } else { Sound::Off };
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
                if let (Kind::Resolution, Some(id)) = (kind, stored.message.map(MessageId)) {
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

    fn about(&self) -> About {
        match self.named {
            Named::Connected => About::Chat,
            Named::Alert { id, .. } => About::Alert(id),
            Named::Report { id, .. } => About::Report(id),
        }
    }

    // What each line names: an alert's id, kind and severity; the connected message by its kind alone; a report by its
    // kind, its period and its part.
    fn said(&self) -> Said {
        let named = |kind| Said {
            alert: None,
            kind,
            severity: None,
            period: None,
            part: None,
        };
        match self.named {
            Named::Connected => named("connected"),
            Named::Alert { id, kind, severity } => Said {
                alert: Some(id.0),
                severity: Some(severity.as_str()),
                ..named(kind.as_str())
            },
            Named::Report { period, part, .. } => Said {
                period: Some(period.to_string()),
                part: part.map(|index| index as u64 + 1),
                ..named("report")
            },
        }
    }

    // The line of one call to the sink, or of a resolution spared: what came of it, and how long it took.
    fn line(
        &self,
        operation: &'static str,
        loud: bool,
        outcome: Result<&'static str, &Refusal>,
        started: Instant,
    ) {
        let door = self.door.as_str();
        let said = self.said();
        let duration_ms = started.elapsed().as_millis() as u64;
        match outcome {
            Ok(outcome) => tracing::info!(
                operation,
                product = "analytics",
                door,
                alert = said.alert,
                kind = said.kind,
                severity = said.severity,
                period = said.period.as_deref(),
                part = said.part,
                loud,
                outcome,
                duration_ms,
                "{outcome}"
            ),
            Err(refusal) => tracing::warn!(
                operation,
                product = "analytics",
                door,
                alert = said.alert,
                kind = said.kind,
                severity = said.severity,
                period = said.period.as_deref(),
                part = said.part,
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
        let operation = match self.named {
            Named::Alert {
                kind: Kind::Edit, ..
            } => "sink.edit",
            _ => "sink.send",
        };
        let said = self.said();
        tracing::warn!(
            operation,
            product = "analytics",
            door = self.door.as_str(),
            alert = said.alert,
            kind = said.kind,
            severity = said.severity,
            period = said.period.as_deref(),
            part = said.part,
            loud = matches!(self.named, Named::Alert { kind, .. } if kind.sound()),
            outcome = "dropped",
            cause = "lock_lost",
            duration_ms = started.elapsed().as_millis() as u64,
            "dropped"
        );
    }
}

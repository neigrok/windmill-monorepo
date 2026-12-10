use crate::{
    Firing, History, Metric, ReadState, RuleId, Rules, Sample, Severity, UnixMillis, Verdict,
};
use std::time::Duration;

// How often a critical alert that is not acknowledged is sent again (spec §13, R-5).
pub const REPEAT_EVERY: Duration = Duration::from_secs(30 * 60);
// How long a change may wait unsent before the service says so (spec §13).
pub const UNSENT_AFTER: Duration = Duration::from_secs(15 * 60);

// An alert's id in the service's own database, which its messages' Acknowledge button carries (spec §8).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AlertId(pub u64);

// Where an alert is in its life (spec §6.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum State {
    Open,
    Acknowledged,
    Resolved,
}

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Acknowledged => "acknowledged",
            Self::Resolved => "resolved",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        [Self::Open, Self::Acknowledged, Self::Resolved]
            .into_iter()
            .find(|state| state.as_str() == name)
    }
}

// An acknowledgement covers the severity the owner's message showed when it was given, and every lower one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Acknowledgement {
    pub at: UnixMillis,
    pub severity: Severity,
}

// One rule firing for one subject (spec D-6): how it last fired, how high it reached, and what was last sent for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Alert {
    pub rule: RuleId,
    pub subject: Metric,
    pub opened_at: UnixMillis,
    pub changed_at: UnixMillis,
    pub firing: Firing,
    pub peak: Severity,
    pub acknowledged: Option<Acknowledgement>,
    pub resolved_at: Option<UnixMillis>,
    pub sent: Option<Sent>,
}

// What one evaluation did to an open alert; `Held` keeps its severity with a newer reading.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Unchanged,
    Held,
    Rose,
    Fell,
    Resolved,
}

// Whether the sink's credentials are set, and since when; while they are not, nothing is sent (spec §6.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sink {
    Configured { since: UnixMillis },
    Unconfigured,
}

// The chat the sink writes to, as the service keeps it (spec §4, §8): HMAC-SHA256 keyed by the bot's token over the chat's
// id, so no chat id is kept, and a new token or chat is one not yet told that the service writes to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChatDigest(pub [u8; 32]);

// What the sink was last given for an alert, and when a critical that is not acknowledged is next due again (spec §6.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sent {
    pub state: State,
    pub severity: Severity,
    pub highest: Severity,
    pub repeat_at: Option<UnixMillis>,
}

// The one message an alert is owed. A new one, an escalation and a repeat bear the alert as it is, with sound for a
// critical; an edit changes the message last sent; a resolution edits it and says so once, quietly; a collapse is the
// one quiet message of an alert that opened and resolved before anything could be sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Message {
    New { sound: bool },
    Escalation,
    Repeat,
    Edit,
    Resolution,
    Collapsed,
}

impl Message {
    // Only a critical rings: an escalation and a repeat are always of one.
    pub fn sound(self) -> bool {
        match self {
            Self::New { sound } => sound,
            Self::Escalation | Self::Repeat => true,
            Self::Edit | Self::Resolution | Self::Collapsed => false,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::New { .. } => "new",
            Self::Escalation => "escalation",
            Self::Repeat => "repeat",
            Self::Edit => "edit",
            Self::Resolution => "resolution",
            Self::Collapsed => "collapsed",
        }
    }
}

// At most one message, the record to keep once the sink takes it, and since when the sink could have taken it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Owed {
    pub message: Option<Message>,
    pub record: Sent,
    pub since: UnixMillis,
}

impl Owed {
    // Since when its message waits on the sink: a record kept with nothing sent never does.
    pub fn waits(&self) -> Option<UnixMillis> {
        self.message.map(|_| self.since)
    }
}

impl Alert {
    // The caller opens one only for a rule and subject with no alert open (INV-7).
    pub fn open(rule: RuleId, subject: Metric, firing: Firing, now: UnixMillis) -> Self {
        Self {
            rule,
            subject,
            opened_at: now,
            changed_at: now,
            firing,
            peak: firing.severity,
            acknowledged: None,
            resolved_at: None,
            sent: None,
        }
    }

    pub fn severity(&self) -> Severity {
        self.firing.severity
    }

    pub fn state(&self) -> State {
        if self.resolved_at.is_some() {
            return State::Resolved;
        }
        if self
            .acknowledged
            .is_some_and(|acknowledgement| acknowledgement.severity >= self.severity())
        {
            return State::Acknowledged;
        }
        State::Open
    }

    // The rule decided how far the severity rises or falls; unknown holds the alert as it is, and resolved stays so.
    pub fn update(&mut self, verdict: Verdict, now: UnixMillis) -> Change {
        if self.resolved_at.is_some() {
            return Change::Unchanged;
        }
        match verdict {
            Verdict::Unknown => Change::Unchanged,
            Verdict::Clear => {
                self.resolved_at = Some(now);
                self.changed_at = now;
                Change::Resolved
            }
            Verdict::Firing(firing) => {
                if firing == self.firing {
                    return Change::Unchanged;
                }
                let before = self.severity();
                self.firing = firing;
                if firing.severity == before {
                    return Change::Held;
                }
                self.changed_at = now;
                if firing.severity < before {
                    return Change::Fell;
                }
                self.peak = self.peak.max(firing.severity);
                Change::Rose
            }
        }
    }

    // The severity a press on one of the alert's messages covers: what the store recorded that message showing, but for
    // the message an edit changes, which an edit the sink took but the store never recorded may have lowered, the lower
    // of that and the alert's severity now, so a doubt errs toward more alerts (spec §6.1).
    pub fn pressed(&self, recorded: Severity, current: bool) -> Severity {
        match current {
            true => recorded.min(self.severity()),
            false => recorded,
        }
    }

    // The owner pressed Acknowledge on a message that showed `shown`, which covers it and every lower severity; false,
    // changing nothing, once resolved or when an acknowledgement covers it already.
    pub fn acknowledge(&mut self, shown: Severity, now: UnixMillis) -> bool {
        let covered = self
            .acknowledged
            .is_some_and(|acknowledgement| acknowledgement.severity >= shown);
        if self.resolved_at.is_some() || covered {
            return false;
        }
        self.acknowledged = Some(Acknowledgement {
            at: now,
            severity: shown,
        });
        self.changed_at = now;
        true
    }

    // The sink took the message `owed` named, so the record of what it shows moves on.
    pub fn delivered(&mut self, record: Sent) {
        self.sent = Some(record);
    }

    // When the clock alone next owes the alert a message: its repeat, while it is open at critical and the sink is set.
    pub fn next_due(&self, sink: Sink) -> Option<UnixMillis> {
        let repeats = self.state() == State::Open && self.severity() == Severity::Critical;
        match sink {
            Sink::Configured { .. } if repeats => self.sent?.repeat_at,
            Sink::Configured { .. } | Sink::Unconfigured => None,
        }
    }

    // The difference between what the alert is and what was last sent for it; a resolution recorded is the last.
    pub fn owed(&self, sink: Sink, now: UnixMillis) -> Option<Owed> {
        if self.sent.is_some_and(|sent| sent.state == State::Resolved) {
            return None;
        }
        let state = self.state();
        let severity = self.severity();
        let reached = self
            .sent
            .map_or(self.peak, |sent| sent.highest.max(self.peak));
        let repeats = state == State::Open && severity == Severity::Critical;
        let every = i64::try_from(REPEAT_EVERY.as_millis()).unwrap_or(i64::MAX);
        let next_repeat = || repeats.then(|| UnixMillis(now.0.saturating_add(every)));
        let record = |highest, repeat_at| Sent {
            state,
            severity,
            highest,
            repeat_at,
        };
        let Sink::Configured { since: configured } = sink else {
            // Spared rather than sent, so a resolution that came while nothing could be sent is never owed later.
            if state != State::Resolved {
                return None;
            }
            return Some(Owed {
                message: None,
                record: record(reached, None),
                since: self.changed_at,
            });
        };
        let owe = |message, record, since: UnixMillis| {
            Some(Owed {
                message: Some(message),
                record,
                since: since.max(configured),
            })
        };
        let Some(sent) = self.sent else {
            if state == State::Resolved {
                let collapsed = Sent {
                    severity: self.peak,
                    ..record(self.peak, None)
                };
                return owe(Message::Collapsed, collapsed, self.changed_at);
            }
            let new = Message::New {
                sound: severity == Severity::Critical,
            };
            return owe(new, record(severity, next_repeat()), self.changed_at);
        };
        if state == State::Resolved {
            return owe(Message::Resolution, record(reached, None), self.changed_at);
        }
        // Only a critical lies above a warning, so an escalation is always to critical.
        if severity > sent.highest {
            return owe(
                Message::Escalation,
                record(severity, next_repeat()),
                self.changed_at,
            );
        }
        if let Some(due) = sent.repeat_at.filter(|due| repeats && now >= *due) {
            return owe(Message::Repeat, record(sent.highest, next_repeat()), due);
        }
        if (state, severity) == (sent.state, sent.severity) {
            return None;
        }
        let repeat_at = sent.repeat_at.filter(|_| repeats).or_else(next_repeat);
        owe(
            Message::Edit,
            record(sent.highest, repeat_at),
            self.changed_at,
        )
    }
}

// How long a sender waits after refusals in a row (spec §6.2): `first` after the first, doubling, at most `most`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Backoff {
    pub first: Duration,
    pub most: Duration,
}

impl Backoff {
    // DELIVERY_BACKOFF (spec §13).
    pub const DELIVERY: Self = Self {
        first: Duration::from_secs(5),
        most: Duration::from_secs(5 * 60),
    };

    pub fn after(self, refusals: u32) -> Duration {
        let Some(doublings) = refusals.checked_sub(1) else {
            return Duration::ZERO;
        };
        self.first
            .saturating_mul(2u32.saturating_pow(doublings))
            .min(self.most)
    }
}

// The messages the sink has not taken, once the oldest has waited past its bound (spec §6.2): how many, and how long the
// oldest has waited since the sink could first have taken it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unsent {
    pub count: usize,
    pub waited: Duration,
}

impl Unsent {
    // `waiting` holds, for each message the sink has not taken, since when it could have.
    pub fn of(waiting: &[UnixMillis], now: UnixMillis, bound: Duration) -> Option<Self> {
        let oldest = waiting.iter().min()?;
        let waited = Duration::from_millis(u64::try_from(now.0.saturating_sub(oldest.0)).ok()?);
        (waited > bound).then_some(Self {
            count: waiting.len(),
            waited,
        })
    }
}

// What judging a source's rules after one of its readings did to their alerts (spec §10.1): the alerts opened, each open
// alert's change, and how many subjects were judged and how many of them answered unknown. An open alert of the source
// that no rule watches any more is resolved as retired.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Judgement {
    pub opened: Vec<Alert>,
    pub changed: Vec<(AlertId, Alert, Change)>,
    pub retired: Vec<(AlertId, Alert)>,
    pub judged: usize,
    pub unknown: usize,
}

impl Judgement {
    // `samples` are the source's history from `Rules::reads`; `open` every alert not resolved, of any source.
    pub fn new(
        rules: &Rules,
        read: ReadState,
        samples: &[(UnixMillis, Sample)],
        open: &[(AlertId, Alert)],
        now: UnixMillis,
    ) -> Self {
        let source = read.source;
        let mine: Vec<(AlertId, Alert)> = open
            .iter()
            .filter(|(_, alert)| alert.subject.source() == Some(source))
            .cloned()
            .collect();
        let mut judgement = Self {
            retired: rules.retire(&mine, now),
            ..Self::default()
        };
        for rule in rules.of(source) {
            for &subject in rule.subjects() {
                let reads = rule.reads(subject, now);
                let history = History::new(
                    read,
                    samples.iter().copied().filter(|(at, sample)| {
                        *at >= reads.since && reads.metrics.contains(&sample.metric)
                    }),
                );
                let current = mine
                    .iter()
                    .find(|(_, alert)| alert.subject == subject && rule.watches(alert));
                let verdict = rule.evaluate(
                    subject,
                    &history,
                    now,
                    current.map(|(_, alert)| &alert.firing),
                );
                judgement.judged += 1;
                if verdict == Verdict::Unknown {
                    judgement.unknown += 1;
                }
                match (current, verdict) {
                    (None, Verdict::Firing(firing)) => {
                        let alert = Alert::open(rule.id().clone(), subject, firing, now);
                        judgement.opened.push(alert);
                    }
                    (None, Verdict::Clear | Verdict::Unknown) => {}
                    (Some((id, alert)), verdict) => {
                        let mut alert = alert.clone();
                        let change = alert.update(verdict, now);
                        if change != Change::Unchanged {
                            judgement.changed.push((*id, alert, change));
                        }
                    }
                }
            }
        }
        judgement
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Acknowledgement, Alert, AlertId, Backoff, Change, Judgement, Message, Owed, REPEAT_EVERY,
        Sent, Sink, State, UNSENT_AFTER, Unsent,
    };
    use crate::{
        CLEAR_AFTER, Facts, Firing, Kind, Metric, Pool, Provider, ReadState, Rule, RuleId, Rules,
        Sample, Severity, Shares, Source, UnixMillis, Verdict,
    };
    use std::time::Duration;

    // A step in an alert's life: an evaluation's verdict, or the owner pressing Acknowledge on a message showing a severity.
    #[derive(Clone, Copy)]
    enum Event {
        Judged(Verdict),
        Pressed(Severity),
    }

    // What a step did.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Did {
        Opened,
        Changed(Change),
        Acknowledged(bool),
    }

    // What a step did, and then the alert's state, severity and the highest severity it reached.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct Step(Did, State, Severity, Severity);

    fn minute(count: i64) -> UnixMillis {
        UnixMillis(1_800_000_000_000 + count * 60_000)
    }

    fn firing(severity: Severity, spent: i64) -> Firing {
        Firing::new(
            severity,
            Facts::Level {
                spent,
                held: 0,
                limit: 1000,
                resets_at: minute(1440),
            },
            minute(0),
        )
    }

    fn record(state: State, severity: Severity, highest: Severity, repeat_at: Option<i64>) -> Sent {
        Sent {
            state,
            severity,
            highest,
            repeat_at: repeat_at.map(minute),
        }
    }

    fn opened(severity: Severity) -> Alert {
        Alert::open(
            RuleId::new("ai.free_day.level").unwrap(),
            Metric::PoolSpent(Pool::FreeDay),
            firing(severity, 900),
            minute(0),
        )
    }

    // Plays events a minute apart as the sender would, which opens an alert on a firing when none is open (INV-7).
    fn life(events: &[Event]) -> Vec<Step> {
        let mut open: Option<Alert> = None;
        let mut steps = Vec::new();
        for (step, event) in events.iter().enumerate() {
            let now = minute(i64::try_from(step).unwrap());
            let (did, alert) = match (open.take(), *event) {
                (None, Event::Judged(Verdict::Firing(firing))) => {
                    let alert = Alert::open(
                        RuleId::new("ai.free_day.level").unwrap(),
                        Metric::PoolSpent(Pool::FreeDay),
                        firing,
                        now,
                    );
                    (Did::Opened, alert)
                }
                (Some(mut alert), Event::Judged(verdict)) => {
                    (Did::Changed(alert.update(verdict, now)), alert)
                }
                (Some(mut alert), Event::Pressed(shown)) => {
                    (Did::Acknowledged(alert.acknowledge(shown, now)), alert)
                }
                (None, _) => panic!("no alert is open at step {step}"),
            };
            steps.push(Step(did, alert.state(), alert.severity(), alert.peak));
            open = (alert.state() != State::Resolved).then_some(alert);
        }
        steps
    }

    #[test]
    fn an_alert_opens_rises_falls_holds_and_resolves_as_its_rule_answers_and_takes_acknowledgements()
     {
        let warning = Event::Judged(Verdict::Firing(firing(Severity::Warning, 850)));
        let newer_warning = Event::Judged(Verdict::Firing(firing(Severity::Warning, 870)));
        let critical = Event::Judged(Verdict::Firing(firing(Severity::Critical, 960)));
        let clear = Event::Judged(Verdict::Clear);
        let unknown = Event::Judged(Verdict::Unknown);
        let (open, acknowledged, resolved) = (State::Open, State::Acknowledged, State::Resolved);
        let (low, high) = (Severity::Warning, Severity::Critical);
        let vectors = [
            (
                "it opens at its severity, rises at once, falls when its rule lowers it, and resolves",
                life(&[warning, critical, warning, clear]),
                vec![
                    Step(Did::Opened, open, low, low),
                    Step(Did::Changed(Change::Rose), open, high, high),
                    Step(Did::Changed(Change::Fell), open, low, high),
                    Step(Did::Changed(Change::Resolved), resolved, low, high),
                ],
            ),
            (
                "firing again after it resolved opens a new one",
                life(&[critical, clear, warning]),
                vec![
                    Step(Did::Opened, open, high, high),
                    Step(Did::Changed(Change::Resolved), resolved, high, high),
                    Step(Did::Opened, open, low, low),
                ],
            ),
            (
                "unknown holds an open alert as it is",
                life(&[critical, unknown, unknown]),
                vec![
                    Step(Did::Opened, open, high, high),
                    Step(Did::Changed(Change::Unchanged), open, high, high),
                    Step(Did::Changed(Change::Unchanged), open, high, high),
                ],
            ),
            (
                "a newer reading at its severity is held, and the same one again changes nothing",
                life(&[warning, newer_warning, newer_warning]),
                vec![
                    Step(Did::Opened, open, low, low),
                    Step(Did::Changed(Change::Held), open, low, low),
                    Step(Did::Changed(Change::Unchanged), open, low, low),
                ],
            ),
            (
                "an acknowledgement repeated changes nothing",
                life(&[
                    critical,
                    Event::Pressed(Severity::Critical),
                    Event::Pressed(Severity::Critical),
                ]),
                vec![
                    Step(Did::Opened, open, high, high),
                    Step(Did::Acknowledged(true), acknowledged, high, high),
                    Step(Did::Acknowledged(false), acknowledged, high, high),
                ],
            ),
            (
                "a rise above the severity acknowledged leaves it open again",
                life(&[
                    warning,
                    Event::Pressed(Severity::Warning),
                    critical,
                    Event::Pressed(Severity::Critical),
                ]),
                vec![
                    Step(Did::Opened, open, low, low),
                    Step(Did::Acknowledged(true), acknowledged, low, low),
                    Step(Did::Changed(Change::Rose), open, high, high),
                    Step(Did::Acknowledged(true), acknowledged, high, high),
                ],
            ),
            (
                "an acknowledgement at critical covers the fall to warning",
                life(&[critical, Event::Pressed(Severity::Critical), warning]),
                vec![
                    Step(Did::Opened, open, high, high),
                    Step(Did::Acknowledged(true), acknowledged, high, high),
                    Step(Did::Changed(Change::Fell), acknowledged, low, high),
                ],
            ),
            (
                "a press on a message that showed warning leaves a critical open, and one that showed critical covers it",
                life(&[
                    warning,
                    critical,
                    Event::Pressed(Severity::Warning),
                    Event::Pressed(Severity::Warning),
                    Event::Pressed(Severity::Critical),
                    Event::Pressed(Severity::Warning),
                ]),
                vec![
                    Step(Did::Opened, open, low, low),
                    Step(Did::Changed(Change::Rose), open, high, high),
                    Step(Did::Acknowledged(true), open, high, high),
                    Step(Did::Acknowledged(false), open, high, high),
                    Step(Did::Acknowledged(true), acknowledged, high, high),
                    Step(Did::Acknowledged(false), acknowledged, high, high),
                ],
            ),
        ];

        let lived: Vec<(&str, Vec<Step>)> = vectors
            .iter()
            .map(|(name, lived, _)| (*name, lived.clone()))
            .collect();
        let expected: Vec<(&str, Vec<Step>)> = vectors
            .iter()
            .map(|(name, _, expected)| (*name, expected.clone()))
            .collect();
        assert_eq!(lived, expected);
    }

    #[test]
    fn unknown_leaves_every_field_as_it_was_and_a_resolved_alert_takes_no_verdict_and_no_acknowledgement()
     {
        let mut alert = opened(Severity::Critical);
        alert.firing.lower = 2;
        alert.firing.clear = 1;
        let before = alert.clone();

        assert_eq!(alert.update(Verdict::Unknown, minute(5)), Change::Unchanged);
        assert_eq!(alert, before);
        assert_eq!(alert.update(Verdict::Clear, minute(6)), Change::Resolved);
        assert_eq!(
            [
                alert.update(Verdict::Firing(firing(Severity::Critical, 990)), minute(7)),
                alert.update(Verdict::Clear, minute(8)),
            ],
            [Change::Unchanged; 2]
        );
        assert!(!alert.acknowledge(Severity::Critical, minute(9)));
        assert_eq!(
            alert,
            Alert {
                changed_at: minute(6),
                resolved_at: Some(minute(6)),
                ..before
            }
        );
    }

    #[test]
    fn each_alert_is_owed_the_one_message_that_makes_the_sink_show_what_it_is() {
        let alert = |severity: Severity, history: fn(&mut Alert)| {
            let mut alert = opened(severity);
            history(&mut alert);
            alert
        };
        let owed = |message, record, since| {
            Some(Owed {
                message,
                record,
                since: minute(since),
            })
        };
        let configured = Sink::Configured { since: minute(0) };
        let (open, acknowledged, resolved) = (State::Open, State::Acknowledged, State::Resolved);
        let (low, high) = (Severity::Warning, Severity::Critical);
        let vectors: Vec<(&str, Alert, Sink, i64, Option<Owed>)> = vec![
            (
                "a new warning is sent once, without sound",
                alert(Severity::Warning, |_| {}),
                configured,
                0,
                owed(
                    Some(Message::New { sound: false }),
                    record(open, low, low, None),
                    0,
                ),
            ),
            (
                "a new critical is sent with sound and due again after repeat_every",
                alert(Severity::Critical, |_| {}),
                configured,
                1,
                owed(
                    Some(Message::New { sound: true }),
                    record(open, high, high, Some(31)),
                    0,
                ),
            ),
            (
                "a warning sent is never repeated",
                alert(Severity::Warning, |alert| {
                    alert.delivered(record(
                        State::Open,
                        Severity::Warning,
                        Severity::Warning,
                        None,
                    ));
                }),
                configured,
                600,
                None,
            ),
            (
                "a repeat due sends a critical not acknowledged again, with its latest reading",
                alert(Severity::Critical, |alert| {
                    alert.delivered(record(
                        State::Open,
                        Severity::Critical,
                        Severity::Critical,
                        Some(30),
                    ));
                }),
                configured,
                30,
                owed(
                    Some(Message::Repeat),
                    record(open, high, high, Some(60)),
                    30,
                ),
            ),
            (
                "a repeat not yet due is owed nothing",
                alert(Severity::Critical, |alert| {
                    alert.delivered(record(
                        State::Open,
                        Severity::Critical,
                        Severity::Critical,
                        Some(30),
                    ));
                }),
                configured,
                29,
                None,
            ),
            (
                "an acknowledgement edits the message and stops the repeats",
                alert(Severity::Critical, |alert| {
                    alert.delivered(record(
                        State::Open,
                        Severity::Critical,
                        Severity::Critical,
                        Some(30),
                    ));
                    alert.acknowledge(Severity::Critical, minute(10));
                }),
                configured,
                40,
                owed(
                    Some(Message::Edit),
                    record(acknowledged, high, high, None),
                    10,
                ),
            ),
            (
                "an acknowledgement already shown is owed nothing, however late",
                alert(Severity::Critical, |alert| {
                    alert.acknowledge(Severity::Critical, minute(10));
                    alert.delivered(record(
                        State::Acknowledged,
                        Severity::Critical,
                        Severity::Critical,
                        None,
                    ));
                }),
                configured,
                600,
                None,
            ),
            (
                "a rise above the highest severity sent is an escalation, though acknowledged below it",
                alert(Severity::Warning, |alert| {
                    alert.acknowledge(Severity::Warning, minute(5));
                    alert.delivered(record(
                        State::Acknowledged,
                        Severity::Warning,
                        Severity::Warning,
                        None,
                    ));
                    alert.update(Verdict::Firing(firing(Severity::Critical, 960)), minute(20));
                }),
                configured,
                21,
                owed(
                    Some(Message::Escalation),
                    record(open, high, high, Some(51)),
                    20,
                ),
            ),
            (
                "a fall edits the message and sends nothing new",
                alert(Severity::Critical, |alert| {
                    alert.delivered(record(
                        State::Open,
                        Severity::Critical,
                        Severity::Critical,
                        Some(30),
                    ));
                    alert.update(Verdict::Firing(firing(Severity::Warning, 850)), minute(12));
                }),
                configured,
                40,
                owed(Some(Message::Edit), record(open, low, high, None), 12),
            ),
            (
                "a rise back to the highest severity sent edits the message and is due again later",
                alert(Severity::Critical, |alert| {
                    alert.update(Verdict::Firing(firing(Severity::Warning, 850)), minute(12));
                    alert.delivered(record(
                        State::Open,
                        Severity::Warning,
                        Severity::Critical,
                        None,
                    ));
                    alert.update(Verdict::Firing(firing(Severity::Critical, 960)), minute(15));
                }),
                configured,
                16,
                owed(Some(Message::Edit), record(open, high, high, Some(46)), 15),
            ),
            (
                "a resolution edits the message and says so once, quietly",
                alert(Severity::Critical, |alert| {
                    alert.delivered(record(
                        State::Open,
                        Severity::Critical,
                        Severity::Critical,
                        Some(30),
                    ));
                    alert.update(Verdict::Clear, minute(25));
                }),
                configured,
                26,
                owed(
                    Some(Message::Resolution),
                    record(resolved, high, high, None),
                    25,
                ),
            ),
            (
                "a resolution after a rise the sink never showed says the highest severity reached",
                alert(Severity::Warning, |alert| {
                    alert.delivered(record(
                        State::Open,
                        Severity::Warning,
                        Severity::Warning,
                        None,
                    ));
                    alert.update(Verdict::Firing(firing(Severity::Critical, 990)), minute(3));
                    alert.update(Verdict::Firing(firing(Severity::Warning, 850)), minute(9));
                    alert.update(Verdict::Clear, minute(14));
                }),
                configured,
                40,
                owed(
                    Some(Message::Resolution),
                    record(resolved, low, high, None),
                    14,
                ),
            ),
            (
                "a resolution recorded is owed nothing more",
                alert(Severity::Critical, |alert| {
                    alert.update(Verdict::Clear, minute(25));
                    alert.delivered(record(
                        State::Resolved,
                        Severity::Critical,
                        Severity::Critical,
                        None,
                    ));
                }),
                configured,
                600,
                None,
            ),
            (
                "an outage that opened and resolved is sent once, resolved, at the highest severity it reached",
                alert(Severity::Warning, |alert| {
                    alert.update(Verdict::Firing(firing(Severity::Critical, 960)), minute(3));
                    alert.update(Verdict::Firing(firing(Severity::Warning, 850)), minute(9));
                    alert.update(Verdict::Clear, minute(14));
                }),
                configured,
                40,
                owed(
                    Some(Message::Collapsed),
                    record(resolved, high, high, None),
                    14,
                ),
            ),
            (
                "while the sink is not configured, an open alert is owed nothing",
                alert(Severity::Critical, |_| {}),
                Sink::Unconfigured,
                40,
                None,
            ),
            (
                "while the sink is not configured, a resolution is recorded with nothing sent",
                alert(Severity::Critical, |alert| {
                    alert.update(Verdict::Clear, minute(14));
                }),
                Sink::Unconfigured,
                40,
                owed(None, record(resolved, high, high, None), 14),
            ),
            (
                "once configured, a resolution recorded unsent is owed nothing",
                alert(Severity::Critical, |alert| {
                    alert.update(Verdict::Clear, minute(14));
                    alert.delivered(record(
                        State::Resolved,
                        Severity::Critical,
                        Severity::Critical,
                        None,
                    ));
                }),
                configured,
                40,
                None,
            ),
            (
                "once configured, an alert still open is sent, owed from when the sink was configured",
                alert(Severity::Warning, |_| {}),
                Sink::Configured {
                    since: minute(2880),
                },
                2880,
                owed(
                    Some(Message::New { sound: false }),
                    record(open, low, low, None),
                    2880,
                ),
            ),
            (
                "a repeat that fell due before the sink was configured is owed from when it was",
                alert(Severity::Critical, |alert| {
                    alert.delivered(record(
                        State::Open,
                        Severity::Critical,
                        Severity::Critical,
                        Some(30),
                    ));
                }),
                Sink::Configured { since: minute(100) },
                120,
                owed(
                    Some(Message::Repeat),
                    record(open, high, high, Some(150)),
                    100,
                ),
            ),
        ];

        let found: Vec<(&str, Option<Owed>)> = vectors
            .iter()
            .map(|(name, alert, sink, now, _)| (*name, alert.owed(*sink, minute(*now))))
            .collect();
        let expected: Vec<(&str, Option<Owed>)> = vectors
            .iter()
            .map(|(name, _, _, _, owed)| (*name, *owed))
            .collect();
        assert_eq!(found, expected);
        assert_eq!(REPEAT_EVERY.as_secs(), 30 * 60);
    }

    #[test]
    fn a_message_the_sink_took_but_the_store_did_not_record_is_owed_again_and_none_is_lost() {
        let mut alert = opened(Severity::Critical);
        let owed = |repeat_at| Owed {
            message: Some(Message::New { sound: true }),
            record: record(
                State::Open,
                Severity::Critical,
                Severity::Critical,
                Some(repeat_at),
            ),
            since: minute(0),
        };

        let configured = Sink::Configured { since: minute(0) };

        assert_eq!(alert.owed(configured, minute(0)), Some(owed(30)));
        assert_eq!(alert.owed(configured, minute(1)), Some(owed(31)));
        alert.delivered(owed(31).record);
        assert_eq!(alert.owed(configured, minute(2)), None);
    }

    #[test]
    fn an_acknowledgement_covers_the_severity_the_owners_message_shows_and_no_rise_it_never_showed()
    {
        let configured = Sink::Configured { since: minute(0) };
        let mut alert = opened(Severity::Warning);
        alert.delivered(alert.owed(configured, minute(0)).unwrap().record);
        alert.update(Verdict::Firing(firing(Severity::Critical, 960)), minute(5));
        // The rise is not delivered yet, so the message pressed still shows the warning.
        let pressed = [
            alert.acknowledge(Severity::Warning, minute(5)),
            alert.acknowledge(Severity::Warning, minute(6)),
        ];
        let after_pressing = (alert.state(), alert.acknowledged);
        let rise = alert.owed(configured, minute(6));
        alert.delivered(rise.unwrap().record);
        let repeat = alert.owed(configured, minute(36));
        alert.delivered(repeat.unwrap().record);
        let pressed_on_the_critical = alert.acknowledge(Severity::Critical, minute(37));
        let critical = |message, repeat_at, since| {
            Some(Owed {
                message: Some(message),
                record: record(
                    State::Open,
                    Severity::Critical,
                    Severity::Critical,
                    Some(repeat_at),
                ),
                since: minute(since),
            })
        };

        assert_eq!(pressed, [true, false]);
        assert_eq!(
            after_pressing,
            (
                State::Open,
                Some(Acknowledgement {
                    at: minute(5),
                    severity: Severity::Warning
                })
            )
        );
        assert_eq!(
            [rise, repeat],
            [
                critical(Message::Escalation, 36, 5),
                critical(Message::Repeat, 66, 36)
            ]
        );
        assert_eq!(
            (pressed_on_the_critical, alert.state()),
            (true, State::Acknowledged)
        );
    }

    #[test]
    fn a_press_on_the_message_an_edit_changes_covers_the_lower_of_what_it_was_recorded_showing_and_the_alert_now()
     {
        let mut alert = opened(Severity::Critical);
        alert.update(Verdict::Firing(firing(Severity::Warning, 850)), minute(5));
        let fallen = [
            alert.pressed(Severity::Critical, true),
            alert.pressed(Severity::Critical, false),
            alert.pressed(Severity::Warning, true),
        ];
        alert.update(Verdict::Firing(firing(Severity::Critical, 960)), minute(9));
        let risen = [
            alert.pressed(Severity::Warning, true),
            alert.pressed(Severity::Critical, true),
        ];

        assert_eq!(
            fallen,
            [Severity::Warning, Severity::Critical, Severity::Warning]
        );
        assert_eq!(risen, [Severity::Warning, Severity::Critical]);
    }

    #[test]
    fn the_clock_owes_an_alert_its_next_message_only_while_it_repeats_and_the_sink_is_set() {
        let configured = Sink::Configured { since: minute(0) };
        let mut critical = opened(Severity::Critical);
        let unsent = critical.next_due(configured);
        critical.delivered(critical.owed(configured, minute(0)).unwrap().record);
        let open = [
            critical.next_due(configured),
            critical.next_due(Sink::Unconfigured),
        ];
        let mut acknowledged = critical.clone();
        acknowledged.acknowledge(Severity::Critical, minute(3));
        let mut fallen = critical.clone();
        fallen.update(Verdict::Firing(firing(Severity::Warning, 850)), minute(4));
        let mut resolved = critical.clone();
        resolved.update(Verdict::Clear, minute(5));

        assert_eq!(unsent, None);
        assert_eq!(open, [Some(minute(30)), None]);
        assert_eq!(
            [&acknowledged, &fallen, &resolved].map(|alert| alert.next_due(configured)),
            [None, None, None]
        );
    }

    #[test]
    fn each_message_rings_only_for_a_critical_and_names_its_kind() {
        let messages = [
            Message::New { sound: false },
            Message::New { sound: true },
            Message::Escalation,
            Message::Repeat,
            Message::Edit,
            Message::Resolution,
            Message::Collapsed,
        ];

        assert_eq!(
            messages.map(|message| (message.as_str(), message.sound())),
            [
                ("new", false),
                ("new", true),
                ("escalation", true),
                ("repeat", true),
                ("edit", false),
                ("resolution", false),
                ("collapsed", false),
            ]
        );
    }

    #[test]
    fn a_failed_send_backs_off_from_five_seconds_doubling_to_five_minutes() {
        let waits = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, u32::MAX]
            .map(|refusals| Backoff::DELIVERY.after(refusals).as_secs());

        assert_eq!(waits, [0, 5, 10, 20, 40, 80, 160, 300, 300, 300, 300]);
    }

    #[test]
    fn the_oldest_change_not_sent_is_unsent_only_past_unsent_after_counted_from_when_the_sink_was_configured()
     {
        let configured = Sink::Configured { since: minute(10) };
        let older = opened(Severity::Warning);
        let newer = Alert::open(
            RuleId::new("ai.free_month.level").unwrap(),
            Metric::PoolSpent(Pool::FreeMonth),
            firing(Severity::Critical, 960),
            minute(20),
        );
        let spared = Owed {
            message: None,
            record: Sent {
                state: State::Resolved,
                severity: Severity::Warning,
                highest: Severity::Warning,
                repeat_at: None,
            },
            since: minute(0),
        };
        let owed = [
            older.owed(configured, minute(20)).unwrap(),
            newer.owed(configured, minute(20)).unwrap(),
            spared,
        ];
        let waiting: Vec<UnixMillis> = owed.iter().filter_map(Owed::waits).collect();

        assert_eq!(waiting, [minute(10), minute(20)]);
        assert_eq!(
            [
                Unsent::of(&waiting, minute(25), UNSENT_AFTER),
                Unsent::of(&waiting, minute(26), UNSENT_AFTER),
                Unsent::of(&[], minute(600), UNSENT_AFTER),
            ],
            [
                None,
                Some(Unsent {
                    count: 2,
                    waited: Duration::from_secs(16 * 60),
                }),
                None,
            ]
        );
        assert_eq!(UNSENT_AFTER, Duration::from_secs(15 * 60));
    }

    fn rules() -> Rules {
        let rule =
            |id: &str, kind, subjects| Rule::new(RuleId::new(id).unwrap(), kind, subjects).unwrap();
        Rules::new(vec![
            rule(
                "ai.free_day.level",
                Kind::Level {
                    shares: Shares::new(Some(80), Some(95)).unwrap(),
                },
                vec![Metric::PoolSpent(Pool::FreeDay)],
            ),
            rule(
                "ai.fuse.open",
                Kind::Flag {
                    duration: Duration::from_secs(60),
                    severity: Severity::Critical,
                },
                vec![
                    Metric::FusePaused(Provider::Anthropic),
                    Metric::FusePaused(Provider::OpenAi),
                ],
            ),
            rule(
                "one.refund",
                Kind::Count {
                    window: Duration::from_secs(86_400),
                    reaches: 1,
                    severity: Severity::Warning,
                },
                vec![Metric::OnePeriodsRefunded],
            ),
        ])
        .unwrap()
    }

    fn alert_of(rule: &str, subject: Metric, firing: Firing) -> Alert {
        Alert::open(RuleId::new(rule).unwrap(), subject, firing, minute(-30))
    }

    #[test]
    fn judging_a_source_opens_one_alert_per_firing_subject_with_none_open_and_updates_each_open_one()
     {
        let rules = rules();
        let now = minute(0);
        let fired = |severity| Firing::new(severity, Facts::Flag, minute(-30));
        let anthropic = Metric::FusePaused(Provider::Anthropic);
        let openai = Metric::FusePaused(Provider::OpenAi);
        let free_day = Metric::PoolSpent(Pool::FreeDay);
        let reading = |spent: i64, anthropic_paused: i64| {
            let sample = |metric, value| (now, Sample { metric, value });
            vec![
                sample(free_day, spent),
                sample(Metric::PoolHeld(Pool::FreeDay), 0),
                sample(Metric::PoolLimit(Pool::FreeDay), 1000),
                sample(Metric::PoolResetsAt(Pool::FreeDay), minute(1440).0),
                sample(anthropic, anthropic_paused),
                (
                    minute(-2),
                    Sample {
                        metric: openai,
                        value: 1,
                    },
                ),
                sample(openai, 1),
            ]
        };
        let read = |last_ok: i64| ReadState {
            source: Source::Ai,
            last_ok: Some(minute(last_ok)),
        };
        let level_open = (
            AlertId(5),
            alert_of(
                "ai.free_day.level",
                free_day,
                Firing::new(
                    Severity::Warning,
                    Facts::Level {
                        spent: 850,
                        held: 0,
                        limit: 1000,
                        resets_at: minute(1440),
                    },
                    minute(-30),
                ),
            ),
        );
        // The anthropic fuse's alert has seen its flag down at the readings before, one short of CLEAR_AFTER.
        let one_short = Firing {
            lower: CLEAR_AFTER - 1,
            clear: CLEAR_AFTER - 1,
            ..fired(Severity::Critical)
        };
        let others = vec![
            (AlertId(1), alert_of("ai.fuse.open", anthropic, one_short)),
            (
                AlertId(2),
                alert_of(
                    "one.refund",
                    Metric::OnePeriodsRefunded,
                    Firing::new(Severity::Warning, Facts::Count { counted: 1 }, minute(-30)),
                ),
            ),
            (
                AlertId(3),
                alert_of(
                    "ai.free_month.level",
                    Metric::PoolSpent(Pool::FreeMonth),
                    fired(Severity::Warning),
                ),
            ),
        ];
        let with_level = [others.clone(), vec![level_open]].concat();
        // What a judgement did: each alert opened by rule, subject and severity, each change by id, each retired id.
        type Done = (
            Vec<(String, Metric, Severity)>,
            Vec<(u64, Change)>,
            Vec<u64>,
            usize,
            usize,
        );
        let done = |judgement: Judgement| -> Done {
            (
                judgement
                    .opened
                    .iter()
                    .map(|alert| {
                        (
                            alert.rule.as_str().to_owned(),
                            alert.subject,
                            alert.severity(),
                        )
                    })
                    .collect(),
                judgement
                    .changed
                    .iter()
                    .map(|(id, _, change)| (id.0, *change))
                    .collect(),
                judgement.retired.iter().map(|(id, _)| id.0).collect(),
                judgement.judged,
                judgement.unknown,
            )
        };
        let level = "ai.free_day.level".to_owned();
        let fuse = "ai.fuse.open".to_owned();
        let vectors: Vec<(&str, Judgement, Done)> = vec![
            (
                "a firing subject with none open opens one, a clear one at its last reading resolves its own, another source's is untouched",
                Judgement::new(&rules, read(0), &reading(960, 0), &others, now),
                (
                    vec![
                        (level.clone(), free_day, Severity::Critical),
                        (fuse.clone(), openai, Severity::Critical),
                    ],
                    vec![(1, Change::Resolved)],
                    vec![3],
                    3,
                    0,
                ),
            ),
            (
                "a subject with an alert open updates it and opens no second one (INV-7)",
                Judgement::new(&rules, read(0), &reading(960, 1), &with_level, now),
                (
                    vec![(fuse.clone(), openai, Severity::Critical)],
                    vec![(5, Change::Rose), (1, Change::Held)],
                    vec![3],
                    3,
                    0,
                ),
            ),
            (
                "a stale source answers unknown for each subject and changes nothing but what is retired",
                Judgement::new(&rules, read(-11), &reading(960, 0), &with_level, now),
                (vec![], vec![], vec![3], 3, 3),
            ),
        ];

        let found: Vec<(&str, Done)> = vectors
            .iter()
            .map(|(name, judgement, _)| (*name, done(judgement.clone())))
            .collect();
        let expected: Vec<(&str, Done)> = vectors
            .iter()
            .map(|(name, _, done)| (*name, done.clone()))
            .collect();
        assert_eq!(found, expected);
        let first = &vectors[0].1;
        assert_eq!(
            first.opened[1],
            Alert::open(
                RuleId::new("ai.fuse.open").unwrap(),
                openai,
                Firing::new(Severity::Critical, Facts::Flag, now),
                now,
            )
        );
        assert_eq!(
            (
                first.changed[0].1.resolved_at,
                first.retired[0].1.resolved_at
            ),
            (Some(now), Some(now))
        );
    }

    #[test]
    fn an_alert_whose_rule_is_gone_or_no_longer_watches_its_subject_or_kind_is_resolved() {
        let rules = rules();
        let now = minute(0);
        let flag = Firing::new(Severity::Critical, Facts::Flag, minute(-30));
        let level = Firing::new(
            Severity::Warning,
            Facts::Level {
                spent: 850,
                held: 0,
                limit: 1000,
                resets_at: minute(1440),
            },
            minute(-30),
        );
        let count = Firing::new(Severity::Warning, Facts::Count { counted: 1 }, minute(-30));
        let open = vec![
            (
                AlertId(1),
                alert_of("ai.free_day.level", Metric::PoolSpent(Pool::FreeDay), level),
            ),
            (
                AlertId(2),
                alert_of("ai.gone", Metric::PoolSpent(Pool::FreeDay), level),
            ),
            (
                AlertId(3),
                alert_of("ai.fuse.open", Metric::FusePaused(Provider::OpenAi), flag),
            ),
            (
                AlertId(4),
                alert_of("ai.free_day.level", Metric::PoolSpent(Pool::FreeDay), count),
            ),
            (
                AlertId(5),
                alert_of("ai.fuse.open", Metric::PoolSpent(Pool::FreeDay), flag),
            ),
            (
                AlertId(6),
                alert_of("one.refund", Metric::OnePeriodsRefunded, count),
            ),
        ];
        let narrowed = Rules::new(vec![
            rules.all()[0].clone(),
            Rule::new(
                RuleId::new("ai.fuse.open").unwrap(),
                rules.all()[1].kind(),
                vec![Metric::FusePaused(Provider::Anthropic)],
            )
            .unwrap(),
            rules.all()[2].clone(),
        ])
        .unwrap();

        let retired = narrowed.retire(&open, now);

        assert_eq!(
            retired.iter().map(|(id, _)| id.0).collect::<Vec<_>>(),
            [2, 3, 4, 5]
        );
        assert!(retired.iter().all(|(id, alert)| {
            let before = &open.iter().find(|(open, _)| open == id).unwrap().1;
            *alert
                == Alert {
                    resolved_at: Some(now),
                    changed_at: now,
                    ..before.clone()
                }
        }));
        assert_eq!(rules.retire(&open, now).len(), 3);
    }
}

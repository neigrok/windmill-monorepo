use crate::{Firing, Metric, RuleId, Severity, UnixMillis, Verdict};
use std::time::Duration;

// How often a critical alert that is not acknowledged is sent again (spec §13, R-5).
pub const REPEAT_EVERY: Duration = Duration::from_secs(30 * 60);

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

// What the sink was last given for an alert, and when a critical that is not acknowledged is next due again (spec §6.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sent {
    pub state: State,
    pub severity: Severity,
    pub highest: Severity,
    pub repeat_at: Option<UnixMillis>,
}

// The one message an alert is owed. A new one bears the alert as it is, with sound for a critical.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Message {
    New { sound: bool },
    Edit,
    Resolution,
    Collapsed,
}

// At most one message, the record to keep once the sink takes it, and since when the sink could have taken it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Owed {
    pub message: Option<Message>,
    pub record: Sent,
    pub since: UnixMillis,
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

    // Covers the severity the owner's message shows, its own before one is sent; false, changing nothing, if covered.
    pub fn acknowledge(&mut self, now: UnixMillis) -> bool {
        let shown = self.sent.map_or(self.severity(), |sent| sent.severity);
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
        let new = Message::New {
            sound: severity == Severity::Critical,
        };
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
            return owe(new, record(severity, next_repeat()), self.changed_at);
        };
        if state == State::Resolved {
            return owe(Message::Resolution, record(reached, None), self.changed_at);
        }
        if severity > sent.highest {
            return owe(new, record(severity, next_repeat()), self.changed_at);
        }
        if let Some(due) = sent.repeat_at.filter(|due| repeats && now >= *due) {
            return owe(new, record(sent.highest, next_repeat()), due);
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

#[cfg(test)]
mod tests {
    use super::{Acknowledgement, Alert, Change, Message, Owed, REPEAT_EVERY, Sent, Sink, State};
    use crate::{Facts, Firing, Metric, Pool, RuleId, Severity, UnixMillis, Verdict};

    // A step in an alert's life: an evaluation's verdict, or the owner pressing Acknowledge.
    #[derive(Clone, Copy)]
    enum Event {
        Judged(Verdict),
        Pressed,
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
                (Some(mut alert), Event::Pressed) => {
                    (Did::Acknowledged(alert.acknowledge(now)), alert)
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
                life(&[critical, Event::Pressed, Event::Pressed]),
                vec![
                    Step(Did::Opened, open, high, high),
                    Step(Did::Acknowledged(true), acknowledged, high, high),
                    Step(Did::Acknowledged(false), acknowledged, high, high),
                ],
            ),
            (
                "a rise above the severity acknowledged leaves it open again",
                life(&[warning, Event::Pressed, critical, Event::Pressed]),
                vec![
                    Step(Did::Opened, open, low, low),
                    Step(Did::Acknowledged(true), acknowledged, low, low),
                    Step(Did::Changed(Change::Rose), open, high, high),
                    Step(Did::Acknowledged(true), acknowledged, high, high),
                ],
            ),
            (
                "an acknowledgement at critical covers the fall to warning",
                life(&[critical, Event::Pressed, warning]),
                vec![
                    Step(Did::Opened, open, high, high),
                    Step(Did::Acknowledged(true), acknowledged, high, high),
                    Step(Did::Changed(Change::Fell), acknowledged, low, high),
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
        assert!(!alert.acknowledge(minute(9)));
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
                    Some(Message::New { sound: true }),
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
                    alert.acknowledge(minute(10));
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
                    alert.acknowledge(minute(10));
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
                "a rise above the highest severity sent is a new message, though acknowledged below it",
                alert(Severity::Warning, |alert| {
                    alert.acknowledge(minute(5));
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
                    Some(Message::New { sound: true }),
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
                    Some(Message::New { sound: true }),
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
        let pressed = [alert.acknowledge(minute(5)), alert.acknowledge(minute(6))];
        let after_pressing = (alert.state(), alert.acknowledged);
        let rise = alert.owed(configured, minute(6));
        alert.delivered(rise.unwrap().record);
        let repeat = alert.owed(configured, minute(36));
        alert.delivered(repeat.unwrap().record);
        let pressed_on_the_critical = alert.acknowledge(minute(37));
        let critical = |repeat_at, since| {
            Some(Owed {
                message: Some(Message::New { sound: true }),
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
        assert_eq!([rise, repeat], [critical(36, 5), critical(66, 36)]);
        assert_eq!(
            (pressed_on_the_critical, alert.state()),
            (true, State::Acknowledged)
        );
    }
}

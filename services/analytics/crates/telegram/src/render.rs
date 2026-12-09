use std::fmt;

use analytics_domain::{Alert, AlertId, Facts, Message as Kind, Severity, State, UnixMillis};

use crate::Message;

const MINUTE_MS: i128 = 60_000;
const HOUR_MS: i128 = 60 * MINUTE_MS;
const DAY_MS: i128 = 24 * HOUR_MS;

// Messages are built from the domain's typed values and closed labels alone (INV-3): a rule's id, a metric's key and
// subject, amounts, counts and instants. Each line holds a bounded number of them, so every message stays far below
// Telegram's 4096 characters whatever the values.
impl Message {
    // The alert as it is, headed by what this message says of it, with the Acknowledge button while it is open. Times to
    // come say how far off they are from `now`.
    pub fn alert(id: AlertId, alert: &Alert, kind: Kind, now: UnixMillis) -> Self {
        let state = alert.state();
        let severity = Named(alert.severity());
        let head = match (kind, state) {
            (Kind::Escalation, _) => format!("Rose to {}", severity.lower()),
            (Kind::Repeat, _) => format!("Still {}", severity.lower()),
            (Kind::Resolution | Kind::Collapsed, _) | (_, State::Resolved) => "Resolved".to_owned(),
            (Kind::New { .. } | Kind::Edit, State::Open | State::Acknowledged) => {
                severity.to_string()
            }
        };
        let mut message = Message::new()
            .bold(head)
            .text(" · ")
            .code(alert.rule.as_str())
            .line()
            .text(Subject(alert))
            .line();
        message = match alert.firing.facts {
            Facts::Level {
                spent,
                held,
                limit,
                resets_at,
            } => {
                let used = i128::from(spent) + i128::from(held);
                message
                    .text(format!(
                        "Used: {} of {}{}",
                        Usd(used),
                        Usd(limit.into()),
                        Share(used, limit)
                    ))
                    .line()
                    .text(format!(
                        "Spent: {}, held: {}",
                        Usd(spent.into()),
                        Usd(held.into())
                    ))
                    .line()
                    .text(format!("Resets: {}", Utc { at: resets_at, now }))
                    .line()
            }
            Facts::Runway {
                spent,
                limit,
                resets_at,
                reaches_at,
            } => {
                let reaches = match reaches_at {
                    Some(at) => Utc { at, now }.to_string(),
                    None => "not projected".to_owned(),
                };
                message
                    .text(format!(
                        "Spent: {} of {}{}",
                        Usd(spent.into()),
                        Usd(limit.into()),
                        Share(spent.into(), limit)
                    ))
                    .line()
                    .text(format!("Reaches the limit: {reaches}"))
                    .line()
                    .text(format!("Resets: {}", Utc { at: resets_at, now }))
                    .line()
            }
            Facts::Flag => message,
            Facts::Count { counted } => message.text(format!("Counted: {counted}")).line(),
        };
        message = message
            .text(format!(
                "Read: {}",
                Utc {
                    at: alert.firing.read_at,
                    now
                }
            ))
            .line()
            .text(format!(
                "Opened: {}",
                Utc {
                    at: alert.opened_at,
                    now
                }
            ));
        // A resolved alert keeps the acknowledgement it was given.
        if let (State::Acknowledged | State::Resolved, Some(acknowledgement)) =
            (state, alert.acknowledged)
        {
            message = message.line().text(format!(
                "Acknowledged: {}",
                Utc {
                    at: acknowledgement.at,
                    now
                }
            ));
        }
        if let Some(resolved_at) = alert.resolved_at {
            message = message.line().text(format!(
                "Resolved: {}, reached {}",
                Utc {
                    at: resolved_at,
                    now
                },
                Named(alert.peak).lower()
            ));
        }
        match state {
            State::Open => message.acknowledge(id),
            State::Acknowledged | State::Resolved => message,
        }
    }

    // The one quiet message that tells a chat, once for each chat and token, that the service writes to it (spec §8).
    pub fn connected() -> Self {
        Message::new()
            .bold("Connected")
            .line()
            .text("Alerts from Windmill analytics come to this chat, and are acknowledged here.")
    }

    // The one quiet message that says an alert resolved and the highest severity it reached.
    pub fn resolution(alert: &Alert, now: UnixMillis) -> Self {
        let resolved_at = alert.resolved_at.unwrap_or(alert.changed_at);
        Message::new()
            .bold("Resolved")
            .text(" · ")
            .code(alert.rule.as_str())
            .line()
            .text(Subject(alert))
            .line()
            .text(format!("Reached: {}", Named(alert.peak).lower()))
            .line()
            .text(format!(
                "Opened: {}",
                Utc {
                    at: alert.opened_at,
                    now
                }
            ))
            .line()
            .text(format!(
                "Resolved: {}",
                Utc {
                    at: resolved_at,
                    now
                }
            ))
    }
}

struct Named(Severity);

impl Named {
    fn lower(&self) -> &'static str {
        self.0.as_str()
    }
}

impl fmt::Display for Named {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self.0 {
            Severity::Warning => "Warning",
            Severity::Critical => "Critical",
        })
    }
}

// The metric the alert watches and its subject, by their keys.
struct Subject<'a>(&'a Alert);

impl fmt::Display for Subject<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let metric = self.0.subject;
        match metric.subject() {
            Some(subject) => write!(formatter, "{} · {subject}", metric.key()),
            None => formatter.write_str(metric.key()),
        }
    }
}

// An amount of nano-USD in dollars and cents, the fraction of a cent cut off.
struct Usd(i128);

impl fmt::Display for Usd {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sign = if self.0 < 0 { "-" } else { "" };
        let nanos = self.0.unsigned_abs();
        let dollars = nanos / 1_000_000_000;
        let cents = nanos % 1_000_000_000 / 10_000_000;
        write!(formatter, "{sign}${dollars}.{cents:02}")
    }
}

// What share of a limit an amount is, in whole percent rounded down; nothing for a limit of none.
struct Share(i128, i64);

impl fmt::Display for Share {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Share(amount, limit) = *self;
        if limit <= 0 {
            return Ok(());
        }
        write!(
            formatter,
            " ({}%)",
            amount.saturating_mul(100) / i128::from(limit)
        )
    }
}

// An instant in UTC, with its date when it is not on `now`'s UTC day; one still to come also says how far off it is.
struct Utc {
    at: UnixMillis,
    now: UnixMillis,
}

impl fmt::Display for Utc {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let at = i128::from(self.at.0);
        let now = i128::from(self.now.0);
        let day = at.div_euclid(DAY_MS);
        let minute_of_day = at.rem_euclid(DAY_MS) / MINUTE_MS;
        let clock = format!("{:02}:{:02} UTC", minute_of_day / 60, minute_of_day % 60);
        let shown = match day == now.div_euclid(DAY_MS) {
            true => clock,
            false => format!("{} {clock}", Date(day)),
        };
        let ahead = at - now;
        if ahead <= 0 {
            return formatter.write_str(&shown);
        }
        let span = match ahead {
            ahead if ahead >= DAY_MS => {
                format!("{} d {} h", ahead / DAY_MS, ahead % DAY_MS / HOUR_MS)
            }
            ahead if ahead >= HOUR_MS => {
                format!("{} h {} min", ahead / HOUR_MS, ahead % HOUR_MS / MINUTE_MS)
            }
            ahead if ahead >= MINUTE_MS => format!("{} min", ahead / MINUTE_MS),
            _ => "under a minute".to_owned(),
        };
        write!(formatter, "in {span} ({shown})")
    }
}

// A UTC day, counted from the Unix epoch, as its proleptic Gregorian date.
struct Date(i128);

impl fmt::Display for Date {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Days to a civil date, after Howard Hinnant's days_from_civil inverse: eras of 400 years from 0000-03-01.
        let shifted = self.0 + 719_468;
        let era = shifted.div_euclid(146_097);
        let day_of_era = shifted.rem_euclid(146_097);
        let year_of_era =
            (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
        let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
        let month_from_march = (5 * day_of_year + 2) / 153;
        let day = day_of_year - (153 * month_from_march + 2) / 5 + 1;
        let month = if month_from_march < 10 {
            month_from_march + 3
        } else {
            month_from_march - 9
        };
        let year = era * 400 + year_of_era + i128::from(month <= 2);
        write!(formatter, "{year:04}-{month:02}-{day:02}")
    }
}

#[cfg(test)]
mod tests {
    use analytics_domain::{
        Alert, AlertId, Facts, Firing, Message as Kind, Metric, Pool, Provider, RuleId, Severity,
        UnixMillis, Verdict,
    };
    use serde_json::{Value, json};

    use crate::{ChatId, Message};

    // 2026-12-09 10:00 UTC, and minutes from it.
    fn minute(minutes: i64) -> UnixMillis {
        UnixMillis(1_796_810_400_000 + minutes * 60_000)
    }

    fn level(severity: Severity) -> Alert {
        Alert::open(
            RuleId::new("ai.free_day.level").unwrap(),
            Metric::PoolSpent(Pool::FreeDay),
            Firing::new(
                severity,
                Facts::Level {
                    spent: 9_604_999_999,
                    held: 150_000_000,
                    limit: 10_000_000_000,
                    resets_at: minute(245),
                },
                minute(0),
            ),
            minute(0),
        )
    }

    fn body(message: &Message) -> Value {
        message.body(ChatId(7)).unwrap()
    }

    fn button(alert: u64) -> Value {
        json!({"inline_keyboard": [[{"text": "Acknowledge", "callback_data": alert.to_string()}]]})
    }

    #[test]
    fn an_alert_renders_from_typed_values_with_its_button_only_while_open_and_keeps_its_acknowledgement_once_resolved()
     {
        let opened = level(Severity::Warning);
        let mut risen = opened.clone();
        risen.update(
            Verdict::Firing(Firing::new(
                Severity::Critical,
                opened.firing.facts,
                minute(5),
            )),
            minute(5),
        );
        let mut acknowledged = risen.clone();
        acknowledged.acknowledge(Severity::Critical, minute(7));
        let mut resolved = acknowledged.clone();
        resolved.update(Verdict::Clear, minute(50));
        let facts = "ai.pool.spent · free_day\nUsed: $9.75 of $10.00 (97%)\nSpent: $9.60, held: $0.15\n\
                     Resets: in 3 h 5 min (14:05 UTC)\n";
        let rendered = [
            (&opened, Kind::New { sound: false }),
            (&risen, Kind::Escalation),
            (&risen, Kind::Repeat),
            (&acknowledged, Kind::Edit),
            (&resolved, Kind::Resolution),
        ]
        .map(|(alert, kind)| body(&Message::alert(AlertId(12), alert, kind, minute(60))));

        let text = |head: &str, read: &str, tail: &str| {
            format!(
                "<b>{head}</b> · <code>ai.free_day.level</code>\n{facts}Read: {read}\nOpened: 10:00 UTC{tail}"
            )
        };
        let sent = |text: String, markup: Option<Value>| {
            let mut body = json!({"chat_id": 7, "text": text, "parse_mode": "HTML"});
            if let Some(markup) = markup {
                body["reply_markup"] = markup;
            }
            body
        };
        assert_eq!(
            rendered,
            [
                sent(text("Warning", "10:00 UTC", ""), Some(button(12))),
                sent(text("Rose to critical", "10:05 UTC", ""), Some(button(12))),
                sent(text("Still critical", "10:05 UTC", ""), Some(button(12))),
                sent(
                    text("Critical", "10:05 UTC", "\nAcknowledged: 10:07 UTC"),
                    None
                ),
                sent(
                    text(
                        "Resolved",
                        "10:05 UTC",
                        "\nAcknowledged: 10:07 UTC\nResolved: 10:50 UTC, reached critical"
                    ),
                    None
                ),
            ]
        );
    }

    #[test]
    fn a_resolution_and_a_collapse_render_quietly_the_highest_severity_reached() {
        let mut collapsed = level(Severity::Critical);
        collapsed.update(
            Verdict::Firing(Firing::new(
                Severity::Warning,
                collapsed.firing.facts,
                minute(20),
            )),
            minute(20),
        );
        collapsed.update(Verdict::Clear, minute(90));
        let counted = Alert::open(
            RuleId::new("one.refund").unwrap(),
            Metric::OnePeriodsRefunded,
            Firing::new(Severity::Warning, Facts::Count { counted: 2 }, minute(0)),
            minute(0),
        );
        let fuse = Alert::open(
            RuleId::new("ai.fuse.open").unwrap(),
            Metric::FusePaused(Provider::Anthropic),
            Firing::new(Severity::Critical, Facts::Flag, minute(0)),
            minute(0),
        );

        assert_eq!(
            body(&Message::resolution(&collapsed, minute(95)))["text"],
            "<b>Resolved</b> · <code>ai.free_day.level</code>\nai.pool.spent · free_day\nReached: critical\n\
             Opened: 10:00 UTC\nResolved: 11:30 UTC"
        );
        assert_eq!(
            [&counted, &fuse].map(|alert| body(&Message::alert(
                AlertId(3),
                alert,
                Kind::New { sound: true },
                minute(1)
            ))["text"]
                .clone()),
            [
                "<b>Warning</b> · <code>one.refund</code>\none.periods_refunded\nCounted: 2\nRead: 10:00 UTC\n\
                 Opened: 10:00 UTC",
                "<b>Critical</b> · <code>ai.fuse.open</code>\nai.fuse.paused · anthropic\nRead: 10:00 UTC\n\
                 Opened: 10:00 UTC",
            ]
        );
    }

    #[test]
    fn the_connected_message_says_what_comes_to_the_chat_with_no_button() {
        assert_eq!(
            body(&Message::connected()),
            json!({"chat_id": 7, "parse_mode": "HTML",
                   "text": "<b>Connected</b>\nAlerts from Windmill analytics come to this chat, and are acknowledged here."})
        );
    }

    #[test]
    fn times_render_in_utc_and_money_exactly_from_nano_usd() {
        let runway = |spent, limit, resets_at, reaches_at| {
            let alert = Alert::open(
                RuleId::new("ai.free_month.runway").unwrap(),
                Metric::PoolSpent(Pool::FreeMonth),
                Firing::new(
                    Severity::Warning,
                    Facts::Runway {
                        spent,
                        limit,
                        resets_at,
                        reaches_at,
                    },
                    minute(-1),
                ),
                minute(-1_500),
            );
            let text =
                body(&Message::alert(AlertId(1), &alert, Kind::Edit, minute(0)))["text"].clone();
            text.as_str()
                .unwrap()
                .lines()
                .skip(2)
                .map(str::to_owned)
                .collect::<Vec<_>>()
        };

        assert_eq!(
            runway(1, 0, minute(30 * 1_440 + 61), Some(minute(0))),
            [
                "Spent: $0.00 of $0.00",
                "Reaches the limit: 10:00 UTC",
                "Resets: in 30 d 1 h (2027-01-08 11:01 UTC)",
                "Read: 09:59 UTC",
                "Opened: 2026-12-08 09:00 UTC",
            ]
        );
        assert_eq!(
            runway(19_999_999, 1_000_000_000, minute(-600 - 1_440 * 365), None),
            [
                "Spent: $0.01 of $1.00 (1%)",
                "Reaches the limit: not projected",
                "Resets: 2025-12-09 00:00 UTC",
                "Read: 09:59 UTC",
                "Opened: 2026-12-08 09:00 UTC",
            ]
        );
        assert_eq!(
            runway(
                -1_005_000_000,
                3,
                UnixMillis(951_782_400_000),
                Some(UnixMillis(minute(0).0 + 59_999))
            ),
            [
                "Spent: -$1.00 of $0.00 (-33500000000%)",
                "Reaches the limit: in under a minute (10:00 UTC)",
                "Resets: 2000-02-29 00:00 UTC",
                "Read: 09:59 UTC",
                "Opened: 2026-12-08 09:00 UTC",
            ]
        );
    }

    #[test]
    fn every_message_stays_far_below_telegrams_limit_at_the_largest_values_its_facts_hold() {
        let rule = RuleId::new(&"a".repeat(64)).unwrap();
        let instants = [i64::MIN, -1, 0, minute(0).0, i64::MAX].map(UnixMillis);
        let amounts = [i64::MIN, i64::MAX];
        let mut facts = vec![Facts::Flag];
        for (&amount, &at) in amounts
            .iter()
            .zip(&instants)
            .chain(amounts.iter().zip(instants.iter().rev()))
        {
            facts.push(Facts::Level {
                spent: amount,
                held: amount,
                limit: 1,
                resets_at: at,
            });
            facts.push(Facts::Runway {
                spent: amount,
                limit: 1,
                resets_at: at,
                reaches_at: Some(at),
            });
            facts.push(Facts::Count { counted: amount });
        }
        let mut longest = 0;
        for subject in Metric::every() {
            for &facts in &facts {
                for &at in &instants {
                    let mut alert = Alert::open(
                        rule.clone(),
                        subject,
                        Firing::new(Severity::Critical, facts, at),
                        at,
                    );
                    alert.acknowledge(Severity::Critical, at);
                    let mut resolved = alert.clone();
                    resolved.update(Verdict::Clear, at);
                    for now in instants {
                        let messages = [
                            Message::alert(AlertId(u64::MAX), &alert, Kind::Escalation, now),
                            Message::alert(AlertId(u64::MAX), &resolved, Kind::Resolution, now),
                            Message::resolution(&resolved, now),
                        ];
                        for message in &messages {
                            let text = body(message)["text"].as_str().unwrap().chars().count();
                            longest = longest.max(text);
                        }
                    }
                }
            }
        }

        // Telegram refuses a message past 4096 characters; the longest any alert can render is a quarter of that.
        assert!(longest < 1_024, "a message renders {longest} characters");
    }
}

use std::fmt;
use std::time::Duration;

use analytics_domain::{
    Accounts, AiMoney, Alert, AlertId, Alerting, CivilDate, Count, DailyReport, Day, Facts,
    Message as Kind, Metric, PoolUse, Read, Severity, State, UnixMillis, Week, WindmillOne,
};

use crate::Message;

const MINUTE_MS: i128 = 60_000;
const HOUR_MS: i128 = 60 * MINUTE_MS;
const DAY_MS: i128 = 24 * HOUR_MS;

// Messages are built from the domain's typed values and closed labels alone (INV-3): a rule's id, a metric's key and
// subject, amounts, counts and instants. Each line holds a bounded number of them, so every alert's message stays far
// below Telegram's limit whatever the values.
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
        let day_ms = DAY_MS as i64;
        let day = self.at.0.div_euclid(day_ms);
        let minute_of_day = i128::from(self.at.0.rem_euclid(day_ms)) / MINUTE_MS;
        let clock = format!("{:02}:{:02} UTC", minute_of_day / 60, minute_of_day % 60);
        let shown = match day == self.now.0.div_euclid(day_ms) {
            true => clock,
            false => format!("{} {clock}", CivilDate(day)),
        };
        let ahead = i128::from(self.at.0) - i128::from(self.now.0);
        if ahead <= 0 {
            return formatter.write_str(&shown);
        }
        write!(formatter, "in {} ({shown})", Span(ahead))
    }
}

// A stretch of time in milliseconds, to the minute: `2 d 4 h`, `3 h 20 min`, `45 min`, or `under a minute`.
struct Span(i128);

impl fmt::Display for Span {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            span if span >= DAY_MS => write!(
                formatter,
                "{} d {} h",
                span / DAY_MS,
                span % DAY_MS / HOUR_MS
            ),
            span if span >= HOUR_MS => {
                write!(
                    formatter,
                    "{} h {} min",
                    span / HOUR_MS,
                    span % HOUR_MS / MINUTE_MS
                )
            }
            span if span >= MINUTE_MS => write!(formatter, "{} min", span / MINUTE_MS),
            _ => formatter.write_str("under a minute"),
        }
    }
}

// The most a part of a report holds: Telegram's limit less a margin, so a part the renderer measured a little short of
// what Telegram counts still fits.
const REPORT_PART: usize = Message::LIMIT - 96;

// A daily report renders from its stored numbers alone (INV-3), each instant against the instant it was built, so a
// part sent again after a restart says what it said the first time.
impl Message {
    // The report's four sections in order (spec §7), joined into as few parts as hold them, a section never split across
    // two. Every section's lists are bounded, so each fits in one part whatever its values.
    pub fn report(report: &DailyReport) -> Vec<Self> {
        let now = report.built_at;
        let sections = [
            Self::ai_money(&report.ai, now),
            Self::accounts(report.period, &report.accounts),
            Self::windmill_one(&report.one, now),
            Self::alerting(report.period, &report.alerts, now),
        ];
        let mut parts: Vec<Self> = Vec::new();
        for section in sections {
            match parts.pop() {
                Some(part) if part.length() + 2 + section.length() <= REPORT_PART => {
                    parts.push(part.then(section))
                }
                Some(part) => parts.extend([part, section]),
                None => parts.push(section),
            }
        }
        parts
    }

    fn ai_money(ai: &AiMoney, now: UnixMillis) -> Self {
        let day = ai.day.0.div_euclid(DAY_MS as i64);
        let mut section = Message::new().bold(format!("AI money · {} UTC", CivilDate(day)));
        for (pool, read) in &ai.day_pools {
            let used = Figure(read, now, |used: &PoolUse| match used.limit {
                Some(limit) => format!(
                    "{} of {}{}",
                    Usd(used.spent.into()),
                    Usd(limit.into()),
                    Share(used.spent.into(), limit)
                ),
                None => format!("{}, no limit", Usd(used.spent.into())),
            });
            section = section.line().text(format!("{}: {used}", pool.as_str()));
        }
        for (pool, read) in &ai.month_pools {
            let used = Figure(read, now, |used: &PoolUse| match used.limit {
                Some(limit) => format!(
                    "{} of {}{} this month",
                    Usd(used.spent.into()),
                    Usd(limit.into()),
                    Share(used.spent.into(), limit)
                ),
                None => format!("{} this month, no limit", Usd(used.spent.into())),
            });
            section = section.line().text(format!("{}: {used}", pool.as_str()));
        }
        for (provider, read) in &ai.fuses {
            let paused = Figure(read, now, |paused: &Duration| match paused.is_zero() {
                true => "closed".to_owned(),
                false => format!("paused {}", Span(paused.as_millis() as i128)),
            });
            section = section
                .line()
                .text(format!("{} fuse: {paused}", provider.as_str()));
        }
        let peak = Figure(&ai.background_hour, now, |peak: &i64| {
            Usd((*peak).into()).to_string()
        });
        section.line().text(format!("Background hour peak: {peak}"))
    }

    fn accounts(period: Day, accounts: &Accounts) -> Self {
        let week = match accounts.week {
            Week::Counted { days: 0, .. } => "not counted".to_owned(),
            Week::Counted { sum, days: 7 } => sum.to_string(),
            Week::Counted { sum, days } => format!("{sum} from {days} days"),
            Week::NotRead => "not read".to_owned(),
        };
        let active: Vec<String> = accounts
            .active
            .iter()
            .map(|(product, count)| format!("{} {}", product.as_str(), Counted(*count)))
            .collect();
        Message::new()
            .bold(format!("Accounts · {period}"))
            .line()
            .text(format!(
                "Created: {} (7 days: {week})",
                Counted(accounts.created)
            ))
            .line()
            .text(format!("Active: {}", active.join(" · ")))
    }

    fn windmill_one(one: &WindmillOne, now: UnixMillis) -> Self {
        let paying = Figure(&one.paying, now, |paying: &i64| paying.to_string());
        Message::new()
            .bold("Windmill One")
            .line()
            .text(format!("Paying now: {paying}"))
            .line()
            .text(format!(
                "Periods started: {} · refunded: {}",
                Counted(one.started),
                Counted(one.refunded)
            ))
    }

    fn alerting(period: Day, alerts: &Alerting, now: UnixMillis) -> Self {
        let mut section = Message::new()
            .bold(format!("Alerts · {period}"))
            .line()
            .text(format!(
                "Opened: {} · resolved: {} · open now: {}",
                alerts.opened, alerts.resolved, alerts.open
            ));
        for line in &alerts.listed {
            let subject = match line.subject {
                Metric::Unknown => Some("unknown"),
                metric => metric.subject(),
            };
            let resolved = match line.resolved_at {
                Some(at) => format!("resolved {}", Utc { at, now }),
                None => "open".to_owned(),
            };
            section = section.line().code(line.rule.as_str());
            if let Some(subject) = subject {
                section = section.text(format!(" · {subject}"));
            }
            section = section.text(format!(
                " · {} · opened {} · {resolved}",
                line.peak.as_str(),
                Utc {
                    at: line.opened_at,
                    now
                }
            ));
        }
        if alerts.unlisted > 0 {
            section = section.line().text(format!("and {} more", alerts.unlisted));
        }
        if alerts.stale.is_empty() {
            return section.line().text("Stale: none");
        }
        for stretch in &alerts.stale {
            section = section.line().text(format!(
                "Stale: {} {} from {}",
                stretch.source.as_str(),
                Span(i128::from(stretch.until.0) - i128::from(stretch.from.0)),
                Utc {
                    at: stretch.from,
                    now
                }
            ));
        }
        if alerts.unlisted_stale > 0 {
            section = section
                .line()
                .text(format!("and {} more stale", alerts.unlisted_stale));
        }
        section
    }
}

// A number read from a source as INV-6 lets it be shown: its value, then when it was last read once that reading is
// stale for the instant the number stands for; or `not read`.
struct Figure<'a, T, F: Fn(&T) -> String>(&'a Read<T>, UnixMillis, F);

impl<T, F: Fn(&T) -> String> fmt::Display for Figure<'_, T, F> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Figure(read, now, shown) = self;
        match read {
            Read::Current(value) => formatter.write_str(&shown(value)),
            Read::Stale { value, read_at } => write!(
                formatter,
                "{} (last read {})",
                shown(value),
                Utc {
                    at: *read_at,
                    now: *now
                }
            ),
            Read::NotRead => formatter.write_str("not read"),
        }
    }
}

// A closed day's count, or why there is none.
struct Counted(Count);

impl fmt::Display for Counted {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Count::Counted(count) => write!(formatter, "{count}"),
            Count::NotCounted => formatter.write_str("not counted"),
            Count::NotRead => formatter.write_str("not read"),
        }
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

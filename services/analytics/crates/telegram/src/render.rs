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
            .text(Subject(alert.subject))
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
            .text(Subject(alert.subject))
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

// The metric an alert watches and its subject, by their keys.
struct Subject(Metric);

impl fmt::Display for Subject {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let metric = self.0;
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

// An instant in UTC, as `Stamp` shows it; one still to come also says how far off it is.
struct Utc {
    at: UnixMillis,
    now: UnixMillis,
}

impl fmt::Display for Utc {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Utc { at, now } = *self;
        let ahead = i128::from(at.0) - i128::from(now.0);
        if ahead <= 0 {
            return write!(formatter, "{}", Stamp { at, now });
        }
        write!(formatter, "in {} ({})", Span(ahead), Stamp { at, now })
    }
}

// An instant in UTC to the minute, with its date when it is not on `now`'s UTC day.
struct Stamp {
    at: UnixMillis,
    now: UnixMillis,
}

impl fmt::Display for Stamp {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let day_ms = DAY_MS as i64;
        if self.at.0.div_euclid(day_ms) != self.now.0.div_euclid(day_ms) {
            return write!(formatter, "{}", Dated(self.at));
        }
        let minute_of_day = i128::from(self.at.0.rem_euclid(day_ms)) / MINUTE_MS;
        write!(
            formatter,
            "{:02}:{:02} UTC",
            minute_of_day / 60,
            minute_of_day % 60
        )
    }
}

// An instant in UTC to the minute, always with its date: `2026-12-10 01:00 UTC`.
struct Dated(UnixMillis);

impl fmt::Display for Dated {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let day_ms = DAY_MS as i64;
        let minute_of_day = i128::from(self.0.0.rem_euclid(day_ms)) / MINUTE_MS;
        write!(
            formatter,
            "{} {:02}:{:02} UTC",
            CivilDate(self.0.0.div_euclid(day_ms)),
            minute_of_day / 60,
            minute_of_day % 60
        )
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

// A daily report renders from its stored numbers alone (INV-3), so a part sent again after a restart says what it said
// the first time. Every instant it shows carries its date, since its sections cover dates other than the build's.
impl Message {
    // The report's opening line, saying when it was built, then its four sections in order (spec §7), joined into as few
    // parts as hold them, a section never split across two. Every section's lists are bounded, so each fits in one part
    // with the opening line whatever its values.
    pub fn report(report: &DailyReport) -> Vec<Self> {
        let opening = Message::new()
            .bold("Daily report")
            .text(format!(" · as of {}", Dated(report.built_at)));
        let sections = [
            Self::ai_money(&report.ai),
            Self::accounts(report.period, &report.accounts),
            Self::windmill_one(report.period, &report.one),
            Self::alerting(report.period, &report.alerts),
        ];
        let mut parts = vec![opening];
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

    fn ai_money(ai: &AiMoney) -> Self {
        let day = ai.day.0.div_euclid(DAY_MS as i64);
        let mut section = Message::new().bold(format!("AI money · {} UTC", CivilDate(day)));
        let pools = (ai.day_pools.iter().map(|pool| (pool, "")))
            .chain(ai.month_pools.iter().map(|pool| (pool, " this month")));
        for ((pool, read), period) in pools {
            let used = Figure(read, |used: &PoolUse| match used.limit {
                Some(limit) => format!(
                    "{} of {}{}{period}",
                    Usd(used.spent.into()),
                    Usd(limit.into()),
                    Share(used.spent.into(), limit)
                ),
                None => format!("{}{period}, no limit read", Usd(used.spent.into())),
            });
            section = section.line().text(format!("{}: {used}", pool.as_str()));
        }
        // The paused time and the peak are counted from the day's readings, so time the AI went unread may hide more.
        let unread = |read_at_all: bool| match read_at_all && !ai.unread.is_zero() {
            true => format!(" (AI unread {})", Span(ai.unread.as_millis() as i128)),
            false => String::new(),
        };
        for (provider, read) in &ai.fuses {
            let paused = Figure(read, |paused: &Duration| match paused.is_zero() {
                true => "closed".to_owned(),
                false => format!("paused {}", Span(paused.as_millis() as i128)),
            });
            section = section.line().text(format!(
                "{} fuse: {paused}{}",
                provider.as_str(),
                unread(!matches!(read, Read::NotRead))
            ));
        }
        let peak = Figure(&ai.background_hour, |peak: &i64| {
            Usd((*peak).into()).to_string()
        });
        section.line().text(format!(
            "Background hour peak: {peak}{}",
            unread(!matches!(ai.background_hour, Read::NotRead))
        ))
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

    fn windmill_one(period: Day, one: &WindmillOne) -> Self {
        let paying = Figure(&one.paying, |paying: &i64| paying.to_string());
        Message::new()
            .bold(format!("Windmill One · {period}"))
            .line()
            .text(format!("Paying now: {paying}"))
            .line()
            .text(format!(
                "Periods started: {} · refunded: {}",
                Counted(one.started),
                Counted(one.refunded)
            ))
    }

    fn alerting(period: Day, alerts: &Alerting) -> Self {
        let mut section = Message::new()
            .bold(format!("Alerts · {period}"))
            .line()
            .text(format!(
                "Opened: {} · resolved: {} · open now: {}",
                alerts.opened, alerts.resolved, alerts.open
            ));
        for line in &alerts.listed {
            let subject = match line.subject {
                Metric::Unknown => " · unknown".to_owned(),
                metric => metric
                    .subject()
                    .map(|subject| format!(" · {subject}"))
                    .unwrap_or_default(),
            };
            let resolved = match line.resolved_at {
                Some(at) => format!("resolved {}", Dated(at)),
                None => "open".to_owned(),
            };
            section = section.line().code(line.rule.as_str()).text(format!(
                "{subject} · {} · opened {} · {resolved}",
                line.peak.as_str(),
                Dated(line.opened_at)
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
                Dated(stretch.from)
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
struct Figure<'a, T, F: Fn(&T) -> String>(&'a Read<T>, F);

impl<T, F: Fn(&T) -> String> fmt::Display for Figure<'_, T, F> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Figure(read, shown) = self;
        match read {
            Read::Current(value) => formatter.write_str(&shown(value)),
            Read::Stale { value, read_at } => {
                write!(
                    formatter,
                    "{} (last read {})",
                    shown(value),
                    Dated(*read_at)
                )
            }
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
    use std::time::Duration;

    use analytics_domain::{
        Accounts, AiMoney, Alert, AlertId, AlertLine, Alerting, Count, DailyReport, Day, Facts,
        Feedback, Firing, Message as Kind, Metric, Pool, PoolUse, Product, Provider,
        REPORT_ALERTS_SHOWN, REPORT_STALE_SHOWN, Read, RuleId, Severity, Source, Stretch,
        UnixMillis, Verdict, Week, WindmillOne,
    };
    use serde_json::{Value, json};

    use super::REPORT_PART;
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
        let reported = Alert::open(
            RuleId::new("feedback.roadmap_report").unwrap(),
            Metric::FeedbackKept(Feedback::RoadmapReport),
            Firing::new(Severity::Warning, Facts::Count { counted: 1 }, minute(0)),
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
            [&counted, &reported, &fuse].map(|alert| body(&Message::alert(
                AlertId(3),
                alert,
                Kind::New { sound: true },
                minute(1)
            ))["text"]
                .clone()),
            [
                "<b>Warning</b> · <code>one.refund</code>\none.periods_refunded\nCounted: 2\nRead: 10:00 UTC\n\
                 Opened: 10:00 UTC",
                "<b>Warning</b> · <code>feedback.roadmap_report</code>\nfeedback.kept · roadmap-report\nCounted: 1\n\
                 Read: 10:00 UTC\nOpened: 10:00 UTC",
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

    // Minutes from the first instant of 2026-12-09 UTC, the date the reports here cover.
    fn since_midnight(minutes: i64) -> UnixMillis {
        UnixMillis(1_796_774_400_000 + minutes * 60_000)
    }

    // The text Telegram shows of a message: its HTML with the tags it parses out and the entities it decodes.
    fn visible(message: &Message) -> String {
        let html = body(message)["text"].as_str().unwrap().to_owned();
        ["<b>", "</b>", "<code>", "</code>"]
            .iter()
            .fold(html, |text, tag| text.replace(tag, ""))
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"")
            .replace("&amp;", "&")
    }

    fn a_report() -> DailyReport {
        let line = |rule: &str, subject, peak, opened, resolved: Option<i64>| AlertLine {
            rule: RuleId::new(rule).unwrap(),
            subject,
            peak,
            opened_at: since_midnight(opened),
            resolved_at: resolved.map(since_midnight),
        };
        DailyReport {
            period: Day(20_796),
            built_at: since_midnight(33 * 60),
            ai: AiMoney {
                day: since_midnight(0),
                day_pools: [
                    (
                        Pool::FreeDay,
                        Read::Current(PoolUse {
                            spent: 1_250_000_000,
                            limit: Some(5_000_000_000),
                        }),
                    ),
                    (
                        Pool::BackgroundDay,
                        Read::Stale {
                            value: PoolUse {
                                spent: 2_000_000_000,
                                limit: None,
                            },
                            read_at: since_midnight(1200),
                        },
                    ),
                ],
                month_pools: [
                    (
                        Pool::FreeMonth,
                        Read::Current(PoolUse {
                            spent: 30_000_000_000,
                            limit: Some(100_000_000_000),
                        }),
                    ),
                    (Pool::BackgroundMonth, Read::NotRead),
                ],
                fuses: [
                    (
                        Provider::Anthropic,
                        Read::Current(Duration::from_secs(22 * 60)),
                    ),
                    (Provider::OpenAi, Read::Current(Duration::ZERO)),
                ],
                background_hour: Read::Current(900_000_000),
                unread: Duration::from_secs(230 * 60),
            },
            accounts: Accounts {
                created: Count::Counted(7),
                week: Week::Counted { sum: 17, days: 5 },
                active: [
                    (Product::Roadmap, Count::Counted(4)),
                    (Product::Journal, Count::NotCounted),
                    (Product::Gym, Count::NotRead),
                ],
            },
            one: WindmillOne {
                paying: Read::Stale {
                    value: 3,
                    read_at: since_midnight(1860),
                },
                started: Count::Counted(1),
                refunded: Count::NotCounted,
            },
            alerts: Alerting {
                opened: 2,
                resolved: 1,
                open: 2,
                listed: vec![
                    line(
                        "ai.fuse",
                        Metric::FusePaused(Provider::Anthropic),
                        Severity::Critical,
                        -100,
                        None,
                    ),
                    line(
                        "ai.free_day.level",
                        Metric::PoolSpent(Pool::FreeDay),
                        Severity::Warning,
                        600,
                        Some(700),
                    ),
                    line(
                        "backend.events.none",
                        Metric::Unknown,
                        Severity::Warning,
                        1500,
                        None,
                    ),
                ],
                unlisted: 3,
                stale: vec![Stretch {
                    source: Source::Ai,
                    from: since_midnight(1210),
                    until: since_midnight(1440),
                }],
                unlisted_stale: 2,
            },
        }
    }

    // A report holding the largest value each of its numbers can, every list full, its instants at `instant` and built
    // at `built_at`.
    fn the_largest(built_at: i64, instant: i64) -> DailyReport {
        let at = UnixMillis(instant);
        let money = Read::Stale {
            value: PoolUse {
                spent: i64::MIN,
                limit: Some(1),
            },
            read_at: at,
        };
        let count = Count::Counted(i64::MIN);
        let subject = Metric::every()
            .into_iter()
            .max_by_key(|metric| metric.subject().map_or(0, str::len))
            .unwrap();
        DailyReport {
            period: Day(i32::MIN),
            built_at: UnixMillis(built_at),
            ai: AiMoney {
                day: at,
                day_pools: [(Pool::BackgroundDay, money), (Pool::BackgroundDay, money)],
                month_pools: [
                    (Pool::BackgroundMonth, money),
                    (Pool::BackgroundMonth, money),
                ],
                fuses: [Provider::Anthropic, Provider::Anthropic].map(|provider| {
                    let paused = Duration::from_millis(u64::MAX);
                    (
                        provider,
                        Read::Stale {
                            value: paused,
                            read_at: at,
                        },
                    )
                }),
                background_hour: Read::Stale {
                    value: i64::MIN,
                    read_at: at,
                },
                unread: Duration::from_millis(u64::MAX),
            },
            accounts: Accounts {
                created: count,
                week: Week::Counted {
                    sum: i64::MIN,
                    days: 6,
                },
                active: Product::ALL.map(|product| (product, count)),
            },
            one: WindmillOne {
                paying: Read::Stale {
                    value: i64::MIN,
                    read_at: at,
                },
                started: count,
                refunded: count,
            },
            alerts: Alerting {
                opened: u64::MAX,
                resolved: u64::MAX,
                open: u64::MAX,
                listed: vec![
                    AlertLine {
                        rule: RuleId::new(&"a".repeat(64)).unwrap(),
                        subject,
                        peak: Severity::Critical,
                        opened_at: at,
                        resolved_at: Some(at),
                    };
                    REPORT_ALERTS_SHOWN
                ],
                unlisted: u64::MAX,
                stale: vec![
                    Stretch {
                        source: Source::Backend,
                        from: UnixMillis(i64::MIN),
                        until: UnixMillis(i64::MAX),
                    };
                    REPORT_STALE_SHOWN
                ],
                unlisted_stale: u64::MAX,
            },
        }
    }

    #[test]
    fn a_daily_report_opens_with_its_build_and_renders_its_four_sections_in_one_part_every_instant_dated_and_no_button()
     {
        let parts: Vec<Value> = Message::report(&a_report()).iter().map(body).collect();

        assert_eq!(
            parts,
            [json!({"chat_id": 7, "parse_mode": "HTML", "text": "\
<b>Daily report</b> · as of 2026-12-10 09:00 UTC

<b>AI money · 2026-12-09 UTC</b>
free_day: $1.25 of $5.00 (25%)
background_day: $2.00, no limit read (last read 2026-12-09 20:00 UTC)
free_month: $30.00 of $100.00 (30%) this month
background_month: not read
anthropic fuse: paused 22 min (AI unread 3 h 50 min)
openai fuse: closed (AI unread 3 h 50 min)
Background hour peak: $0.90 (AI unread 3 h 50 min)

<b>Accounts · 2026-12-09</b>
Created: 7 (7 days: 17 from 5 days)
Active: roadmap 4 · journal not counted · gym not read

<b>Windmill One · 2026-12-09</b>
Paying now: 3 (last read 2026-12-10 07:00 UTC)
Periods started: 1 · refunded: not counted

<b>Alerts · 2026-12-09</b>
Opened: 2 · resolved: 1 · open now: 2
<code>ai.fuse</code> · anthropic · critical · opened 2026-12-08 22:20 UTC · open
<code>ai.free_day.level</code> · free_day · warning · opened 2026-12-09 10:00 UTC · resolved 2026-12-09 11:40 UTC
<code>backend.events.none</code> · unknown · warning · opened 2026-12-10 01:00 UTC · open
and 3 more
Stale: ai 3 h 50 min from 2026-12-09 20:10 UTC
and 2 more stale"})]
        );
    }

    #[test]
    fn the_paused_time_and_the_peak_say_nothing_of_unread_time_when_the_ai_was_read_all_day_or_never()
     {
        let mut report = a_report();
        report.ai.unread = Duration::ZERO;
        let read_all_day = visible(&Message::report(&report)[0]);
        report.ai.unread = Duration::from_secs(60);
        report.ai.fuses = [
            (Provider::Anthropic, Read::NotRead),
            (Provider::OpenAi, Read::NotRead),
        ];
        report.ai.background_hour = Read::NotRead;
        let never_read = visible(&Message::report(&report)[0]);

        let shown = |text: &str| -> Vec<String> {
            text.lines()
                .filter(|line| line.contains(" fuse: ") || line.starts_with("Background"))
                .map(str::to_owned)
                .collect()
        };
        assert_eq!(
            (shown(&read_all_day), shown(&never_read)),
            (
                vec![
                    "anthropic fuse: paused 22 min".to_owned(),
                    "openai fuse: closed".to_owned(),
                    "Background hour peak: $0.90".to_owned()
                ],
                vec![
                    "anthropic fuse: not read".to_owned(),
                    "openai fuse: not read".to_owned(),
                    "Background hour peak: not read".to_owned()
                ]
            )
        );
    }

    #[test]
    fn a_week_with_no_day_counted_and_a_date_with_no_stale_stretch_say_so() {
        let mut report = a_report();
        report.accounts.week = Week::Counted { sum: 0, days: 0 };
        report.alerts.stale = Vec::new();
        report.alerts.unlisted_stale = 0;
        report.alerts.listed = Vec::new();
        report.alerts.unlisted = 0;

        let text = visible(&Message::report(&report)[0]);

        assert_eq!(
            text.lines()
                .filter(|line| line.starts_with("Created") || line.starts_with("Stale"))
                .collect::<Vec<_>>(),
            ["Created: 7 (7 days: not counted)", "Stale: none"]
        );
    }

    #[test]
    fn every_section_fits_one_part_at_its_largest_values_and_a_report_splits_only_between_sections()
    {
        let edges = [i64::MIN, -1, 0, 1_796_774_400_000, i64::MAX];
        let mut longest = 0;
        for built_at in edges {
            for instant in edges {
                let report = the_largest(built_at, instant);
                let sections = [
                    Message::ai_money(&report.ai),
                    Message::accounts(report.period, &report.accounts),
                    Message::windmill_one(report.period, &report.one),
                    Message::alerting(report.period, &report.alerts),
                ];
                let parts = Message::report(&report);

                for message in sections.iter().chain(&parts) {
                    assert_eq!(message.length(), visible(message).encode_utf16().count());
                    longest = longest.max(message.length());
                }
                assert!(
                    sections
                        .iter()
                        .all(|section| section.length() <= REPORT_PART)
                );
                assert!(parts.iter().all(|part| part.length() <= REPORT_PART));
                // No section holds a blank line, so parts that join into the opening line and the sections' text split
                // only between them.
                let joined = sections.into_iter().reduce(Message::then).unwrap();
                let text = parts.iter().map(visible).collect::<Vec<_>>().join("\n\n");
                let (opening, rest) = text.split_once("\n\n").unwrap();
                assert!(opening.starts_with("Daily report · as of "));
                assert_eq!(rest, visible(&joined));
            }
        }

        // The alerts section at these values is the longest any part renders, 3,885 units of the 4,000 a part holds.
        assert_eq!(longest, 3_885);
    }

    #[test]
    fn a_report_shows_numbers_instants_durations_dates_and_closed_labels_and_nothing_else() {
        let mut vocabulary: Vec<String> = [
            "Daily",
            "report",
            "as",
            "unread",
            "AI",
            "money",
            "UTC",
            "of",
            "this",
            "month",
            "no",
            "limit",
            "last",
            "read",
            "not",
            "fuse",
            "paused",
            "closed",
            "Background",
            "hour",
            "peak",
            "Accounts",
            "Created",
            "days",
            "from",
            "counted",
            "Active",
            "Windmill",
            "One",
            "Paying",
            "now",
            "Periods",
            "started",
            "refunded",
            "Alerts",
            "Opened",
            "resolved",
            "open",
            "opened",
            "and",
            "more",
            "Stale",
            "stale",
            "none",
            "in",
            "d",
            "h",
            "min",
            "under",
            "a",
            "minute",
            "warning",
            "critical",
        ]
        .map(str::to_owned)
        .into();
        vocabulary.extend(Pool::ALL.map(|pool| pool.as_str().to_owned()));
        vocabulary.extend(Provider::ALL.map(|provider| provider.as_str().to_owned()));
        vocabulary.extend(Product::ALL.map(|product| product.as_str().to_owned()));
        vocabulary.extend(Source::ALL.map(|source| source.as_str().to_owned()));
        for metric in Metric::every().into_iter().chain([Metric::Unknown]) {
            vocabulary.push(metric.key().to_owned());
            vocabulary.extend(metric.subject().map(str::to_owned));
        }
        let reports = [
            a_report(),
            the_largest(i64::MIN, i64::MAX),
            the_largest(i64::MAX, i64::MIN),
        ];
        let mut words = Vec::new();
        for report in &reports {
            vocabulary.extend(
                report
                    .alerts
                    .listed
                    .iter()
                    .map(|line| line.rule.as_str().to_owned()),
            );
            for part in Message::report(report) {
                let text = visible(&part);
                words.extend(
                    text.split(|character: char| {
                        !(character.is_ascii_alphabetic() || "._".contains(character))
                    })
                    .map(|word| word.trim_matches('.').to_owned())
                    .filter(|word| !word.is_empty()),
                );
            }
        }

        let unknown: Vec<&String> = words
            .iter()
            .filter(|word| !vocabulary.contains(word))
            .collect();
        assert_eq!(unknown, Vec::<&String>::new());
    }
}

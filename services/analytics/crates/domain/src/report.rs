use crate::{
    Alert, Day, Metric, Pool, Product, Provider, RuleId, Sample, Severity, Source, UnixMillis,
};
use std::time::Duration;

// REPORT_AT (spec §13): the owner's wall-clock time of day a daily report is due, counted from the local midnight.
pub const REPORT_AT: Duration = Duration::from_secs(9 * 60 * 60);
// REPORT_ALERTS_SHOWN (spec §13): the most alerts a daily report lists; it counts the rest.
pub const REPORT_ALERTS_SHOWN: usize = 20;
// REPORT_STALE_SHOWN (spec §13): the most stale stretches a daily report lists; it counts the rest.
pub const REPORT_STALE_SHOWN: usize = 5;
const UTC_DAY_MS: i64 = 24 * 60 * 60 * 1000;

// The reports the service keeps (spec §7), a closed set.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ReportKind {
    Daily,
}

impl ReportKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Daily => "daily",
        }
    }
}

// The owner's date a daily report covers, and its instants from one midnight up to the next in the owner's time zone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReportDay {
    pub day: Day,
    pub start: UnixMillis,
    pub end: UnixMillis,
}

// The daily report's clock at an instant (spec §7), as Postgres decides it in the owner's time zone: `due`, the owner's
// REPORT_AT on the latest date whose REPORT_AT has passed; the date before, which that report covers; and the next
// REPORT_AT. The report owed at an instant is the one covering `covers`: an earlier date never built stays unbuilt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReportClock {
    pub due: UnixMillis,
    pub covers: ReportDay,
    pub next: UnixMillis,
}

// A number a report shows from a source's samples (INV-6): current; with the instant it was read, once that lies more
// than its source's STALE_AFTER before the instant the number stands for; or not read at all, as every number of a
// source not configured.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Read<T> {
    Current(T),
    Stale { value: T, read_at: UnixMillis },
    NotRead,
}

impl<T> Read<T> {
    fn new(source: Source, read: Option<(UnixMillis, T)>, stands_at: UnixMillis) -> Self {
        let Some((read_at, value)) = read else {
            return Self::NotRead;
        };
        if stands_at.0.saturating_sub(read_at.0) > millis(source.stale_after()) {
            return Self::Stale { value, read_at };
        }
        Self::Current(value)
    }
}

// A closed day's count from the backend (spec §3.2): counted, a day the backend has not counted, or not read while the
// backend source is not configured.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Count {
    Counted(i64),
    NotCounted,
    NotRead,
}

// The seven days through the report's date: the sum of those the backend counted and how many it counted, or not read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Week {
    Counted { sum: i64, days: u8 },
    NotRead,
}

// What a pool had spent at one reading, in nano-USD, and its limit in force then; none while it was not drawn on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PoolUse {
    pub spent: i64,
    pub limit: Option<i64>,
}

// AI money by the AI service's periods (spec §7, R-6), over `day`, the last UTC day complete at the build, by its first
// instant: each day pool at the day's last reading, each month pool at the latest reading by the build, how long each
// fuse was paused in the day, and the day's highest background hour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AiMoney {
    pub day: UnixMillis,
    pub day_pools: [(Pool, Read<PoolUse>); 2],
    pub month_pools: [(Pool, Read<PoolUse>); 2],
    pub fuses: [(Provider, Read<Duration>); 2],
    pub background_hour: Read<i64>,
}

// The accounts of the report's date: created on it and over the seven days through it, and active on it by product.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Accounts {
    pub created: Count,
    pub week: Week,
    pub active: [(Product, Count); 3],
}

// Windmill One: the accounts paying in production by the build, and the paid periods started and refunded on the date.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindmillOne {
    pub paying: Read<i64>,
    pub started: Count,
    pub refunded: Count,
}

// One alert a report lists: its rule and subject, the highest severity it reached, when it opened and when it resolved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlertLine {
    pub rule: RuleId,
    pub subject: Metric,
    pub peak: Severity,
    pub opened_at: UnixMillis,
    pub resolved_at: Option<UnixMillis>,
}

// A stretch of the report's date in which a source was stale (spec §5.2): from a reading's STALE_AFTER until the next
// reading, or the build when none came.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stretch {
    pub source: Source,
    pub from: UnixMillis,
    pub until: UnixMillis,
}

// The alerts of the report's date: how many opened and resolved in it and how many are open at the build; the alerts
// that did either or are open, the earliest opened first, at most REPORT_ALERTS_SHOWN of them and the rest counted; and
// each source's stale stretches in it, at most REPORT_STALE_SHOWN and the rest counted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Alerting {
    pub opened: u64,
    pub resolved: u64,
    pub open: u64,
    pub listed: Vec<AlertLine>,
    pub unlisted: u64,
    pub stale: Vec<Stretch>,
    pub unlisted_stale: u64,
}

// What a daily report built at an instant reads from the store (spec §7): the AI metrics of the UTC day it reports, from
// the day's start through STALE_AFTER past its end so the day's last fuse reading has its next; each metric whose latest
// sample by the build it shows; each source's reading instants from the last before the date began through the build;
// the closed days from six before the date through it; and every alert not resolved before the date began.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReportReads {
    pub day: Vec<Metric>,
    pub day_since: UnixMillis,
    pub day_until: UnixMillis,
    pub latest: Vec<Metric>,
    pub at: UnixMillis,
    pub readings_since: UnixMillis,
    pub days: (Day, Day),
    pub alerts_since: UnixMillis,
}

impl ReportReads {
    pub fn new(covers: ReportDay, at: UnixMillis) -> Self {
        let utc_day = utc_day(at);
        let mut day: Vec<Metric> = DAY_POOLS
            .iter()
            .flat_map(|&pool| [Metric::PoolSpent(pool), Metric::PoolLimit(pool)])
            .collect();
        day.extend(Provider::ALL.map(Metric::FusePaused));
        day.push(Metric::BackgroundHourUsed);
        let mut latest: Vec<Metric> = MONTH_POOLS
            .iter()
            .flat_map(|&pool| [Metric::PoolSpent(pool), Metric::PoolLimit(pool)])
            .collect();
        latest.push(Metric::OnePaying);
        Self {
            day,
            day_since: utc_day,
            day_until: UnixMillis(utc_day.0 + UTC_DAY_MS + millis(Source::Ai.stale_after())),
            latest,
            at,
            readings_since: covers.start,
            days: (Day(covers.day.0 - 6), covers.day),
            alerts_since: covers.start,
        }
    }
}

// What the store held when a daily report was built, as `ReportReads` names it: the UTC day's AI samples, the latest
// samples, each source's reading instants (the last before the date began among them), the closed days' counts, and the
// alerts, in the order the store keeps them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Observed {
    pub day: Vec<(UnixMillis, Sample)>,
    pub latest: Vec<(UnixMillis, Sample)>,
    pub readings: Vec<(Source, UnixMillis)>,
    pub counts: Vec<(Day, Sample)>,
    pub alerts: Vec<Alert>,
}

// One owner's date summarised for the owner (spec §7, R-6), built once at `built_at` and kept with the numbers it shows:
// every value is a number, an instant, a duration, a date or a label from a closed set (INV-3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DailyReport {
    pub period: Day,
    pub built_at: UnixMillis,
    pub ai: AiMoney,
    pub accounts: Accounts,
    pub one: WindmillOne,
    pub alerts: Alerting,
}

const DAY_POOLS: [Pool; 2] = [Pool::FreeDay, Pool::BackgroundDay];
const MONTH_POOLS: [Pool; 2] = [Pool::FreeMonth, Pool::BackgroundMonth];

impl DailyReport {
    // The report of `covers`, built at `at` from what the store held, where `configured` names the sources the service
    // reads: a source not configured has every number not read.
    pub fn new(
        covers: ReportDay,
        at: UnixMillis,
        configured: &[Source],
        observed: &Observed,
    ) -> Self {
        let reads = |source: Source| configured.contains(&source);
        Self {
            period: covers.day,
            built_at: at,
            ai: AiMoney::new(at, reads(Source::Ai), observed),
            accounts: Accounts::new(covers.day, reads(Source::Backend), &observed.counts),
            one: WindmillOne::new(covers.day, at, reads(Source::Backend), observed),
            alerts: Alerting::new(covers, at, observed),
        }
    }
}

impl AiMoney {
    fn new(at: UnixMillis, configured: bool, observed: &Observed) -> Self {
        let start = utc_day(at);
        let end = UnixMillis(start.0 + UTC_DAY_MS);
        let none = Vec::new();
        let day = if configured { &observed.day } else { &none };
        let latest = if configured { &observed.latest } else { &none };
        let series = |metric: Metric| -> Vec<(UnixMillis, i64)> {
            let mut points: Vec<(UnixMillis, i64)> = day
                .iter()
                .filter(|(_, sample)| sample.metric == metric)
                .map(|(read_at, sample)| (*read_at, sample.value))
                .collect();
            points.sort_by_key(|(read_at, _)| *read_at);
            points
        };
        let of_day = |metric: Metric| -> Vec<(UnixMillis, i64)> {
            series(metric)
                .into_iter()
                .filter(|(read_at, _)| *read_at >= start && *read_at < end)
                .collect()
        };
        // A pool's limit is the one read with its spent, so a pool not drawn on at that reading has none.
        let used = |spent: Option<(UnixMillis, i64)>, limits: &[(UnixMillis, i64)]| {
            spent.map(|(read_at, spent)| {
                let limit = limits
                    .iter()
                    .find(|(limited_at, _)| *limited_at == read_at)
                    .map(|(_, limit)| *limit);
                (read_at, PoolUse { spent, limit })
            })
        };
        let day_pools = DAY_POOLS.map(|pool| {
            let spent = of_day(Metric::PoolSpent(pool)).last().copied();
            let limits = of_day(Metric::PoolLimit(pool));
            (pool, Read::new(Source::Ai, used(spent, &limits), end))
        });
        let latest_of = |metric: Metric| {
            latest
                .iter()
                .filter(|(read_at, sample)| sample.metric == metric && *read_at <= at)
                .map(|(read_at, sample)| (*read_at, sample.value))
                .max_by_key(|(read_at, _)| *read_at)
        };
        let month_pools = MONTH_POOLS.map(|pool| {
            let spent = latest_of(Metric::PoolSpent(pool));
            let limits: Vec<(UnixMillis, i64)> =
                latest_of(Metric::PoolLimit(pool)).into_iter().collect();
            (pool, Read::new(Source::Ai, used(spent, &limits), at))
        });
        // Each reading with the fuse up counts the time to the fuse's next reading, at most STALE_AFTER and never past
        // the day's end.
        let stale_after = millis(Source::Ai.stale_after());
        let fuses = Provider::ALL.map(|provider| {
            let points = series(Metric::FusePaused(provider));
            let mut paused = 0;
            let mut last = None;
            for (index, (read_at, up)) in points.iter().enumerate() {
                if *read_at < start || *read_at >= end {
                    continue;
                }
                last = Some(*read_at);
                if *up == 0 {
                    continue;
                }
                let next = points.get(index + 1).map_or(i64::MAX, |(next, _)| next.0);
                let until = next.min(read_at.0.saturating_add(stale_after)).min(end.0);
                paused += until - read_at.0;
            }
            let duration = Duration::from_millis(u64::try_from(paused).unwrap_or(0));
            (
                provider,
                Read::new(Source::Ai, last.map(|read_at| (read_at, duration)), end),
            )
        });
        let hours = of_day(Metric::BackgroundHourUsed);
        let peak = hours.iter().map(|(_, used)| *used).max();
        let background_hour = peak.zip(hours.last().map(|(read_at, _)| *read_at));
        Self {
            day: start,
            day_pools,
            month_pools,
            fuses,
            background_hour: Read::new(
                Source::Ai,
                background_hour.map(|(peak, read_at)| (read_at, peak)),
                end,
            ),
        }
    }
}

impl Accounts {
    fn new(day: Day, configured: bool, counts: &[(Day, Sample)]) -> Self {
        if !configured {
            return Self {
                created: Count::NotRead,
                week: Week::NotRead,
                active: Product::ALL.map(|product| (product, Count::NotRead)),
            };
        }
        let week: Vec<i64> = counts
            .iter()
            .filter(|(counted, sample)| {
                sample.metric == Metric::AccountsCreated && *counted <= day && counted.0 > day.0 - 7
            })
            .map(|(_, sample)| sample.value)
            .collect();
        Self {
            created: count(day, Metric::AccountsCreated, counts),
            week: Week::Counted {
                sum: week.iter().fold(0, |sum, value| sum.saturating_add(*value)),
                days: u8::try_from(week.len()).unwrap_or(u8::MAX),
            },
            active: Product::ALL
                .map(|product| (product, count(day, Metric::AccountsActive(product), counts))),
        }
    }
}

impl WindmillOne {
    fn new(day: Day, at: UnixMillis, configured: bool, observed: &Observed) -> Self {
        if !configured {
            return Self {
                paying: Read::NotRead,
                started: Count::NotRead,
                refunded: Count::NotRead,
            };
        }
        let paying = observed
            .latest
            .iter()
            .filter(|(read_at, sample)| sample.metric == Metric::OnePaying && *read_at <= at)
            .map(|(read_at, sample)| (*read_at, sample.value))
            .max_by_key(|(read_at, _)| *read_at);
        Self {
            paying: Read::new(Source::Backend, paying, at),
            started: count(day, Metric::OnePeriodsStarted, &observed.counts),
            refunded: count(day, Metric::OnePeriodsRefunded, &observed.counts),
        }
    }
}

impl Alerting {
    fn new(covers: ReportDay, at: UnixMillis, observed: &Observed) -> Self {
        let within = |instant: UnixMillis| instant >= covers.start && instant < covers.end;
        let open = |alert: &Alert| alert.resolved_at.is_none_or(|resolved| resolved > at);
        let opened = observed
            .alerts
            .iter()
            .filter(|alert| within(alert.opened_at))
            .count();
        let resolved = observed
            .alerts
            .iter()
            .filter(|alert| alert.resolved_at.is_some_and(within))
            .count();
        let mut seen: Vec<&Alert> = observed
            .alerts
            .iter()
            .filter(|alert| {
                within(alert.opened_at) || alert.resolved_at.is_some_and(within) || open(alert)
            })
            .collect();
        seen.sort_by_key(|alert| alert.opened_at);
        let listed: Vec<AlertLine> = seen
            .iter()
            .take(REPORT_ALERTS_SHOWN)
            .map(|alert| AlertLine {
                rule: alert.rule.clone(),
                subject: alert.subject,
                peak: alert.peak,
                opened_at: alert.opened_at,
                resolved_at: alert.resolved_at.filter(|resolved| *resolved <= at),
            })
            .collect();
        let stale: Vec<Stretch> = Source::ALL
            .into_iter()
            .flat_map(|source| Stretch::of(source, covers, at, &observed.readings))
            .collect();
        Self {
            opened: opened as u64,
            resolved: resolved as u64,
            open: observed.alerts.iter().filter(|alert| open(alert)).count() as u64,
            unlisted: (seen.len() - listed.len()) as u64,
            listed,
            unlisted_stale: stale.len().saturating_sub(REPORT_STALE_SHOWN) as u64,
            stale: stale.into_iter().take(REPORT_STALE_SHOWN).collect(),
        }
    }
}

impl Stretch {
    // The stretches of `covers` up to `at` in which `source` was stale, from the instants of its readings: a source with
    // no reading before the date is stale from the date's start until its first.
    fn of(
        source: Source,
        covers: ReportDay,
        at: UnixMillis,
        readings: &[(Source, UnixMillis)],
    ) -> Vec<Self> {
        let stale_after = millis(source.stale_after());
        let mut instants: Vec<i64> = readings
            .iter()
            .filter(|(read, read_at)| *read == source && *read_at <= at)
            .map(|(_, read_at)| read_at.0)
            .collect();
        instants.sort_unstable();
        instants.dedup();
        let mut stale: Vec<(i64, i64)> = Vec::new();
        match instants.first() {
            Some(&first) if first > covers.start.0 => stale.push((covers.start.0, first)),
            None => stale.push((covers.start.0, at.0)),
            Some(_) => {}
        }
        for pair in instants.windows(2) {
            stale.push((pair[0].saturating_add(stale_after), pair[1]));
        }
        if let Some(&last) = instants.last() {
            stale.push((last.saturating_add(stale_after), at.0));
        }
        let (start, end) = (covers.start.0, covers.end.0.min(at.0));
        stale
            .into_iter()
            .map(|(from, until)| (from.max(start), until.min(end)))
            .filter(|(from, until)| from < until)
            .map(|(from, until)| Self {
                source,
                from: UnixMillis(from),
                until: UnixMillis(until),
            })
            .collect()
    }
}

fn count(day: Day, metric: Metric, counts: &[(Day, Sample)]) -> Count {
    counts
        .iter()
        .find(|(counted, sample)| *counted == day && sample.metric == metric)
        .map_or(Count::NotCounted, |(_, sample)| {
            Count::Counted(sample.value)
        })
}

// The UTC day before the one `at` falls in, the last complete at `at`, by its first instant.
fn utc_day(at: UnixMillis) -> UnixMillis {
    UnixMillis(at.0.div_euclid(UTC_DAY_MS) * UTC_DAY_MS - UTC_DAY_MS)
}

fn millis(duration: Duration) -> i64 {
    i64::try_from(duration.as_millis()).unwrap_or(i64::MAX)
}

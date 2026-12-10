use crate::{
    Alert, Day, Metric, Pool, Product, Provider, RuleId, Sample, Severity, Source, UnixMillis,
};
use std::time::Duration;

// REPORT_AT (spec §13): the owner's wall-clock time of day a daily report is due, counted from the local midnight.
pub const REPORT_AT: Duration = Duration::from_secs(9 * 60 * 60);
// REPORT_ALERTS_SHOWN (spec §13): the most alerts a daily report lists; it counts the rest.
pub const REPORT_ALERTS_SHOWN: usize = 20;
// REPORT_STALE_SHOWN (spec §13): the most stale stretches a daily report lists; it counts the rest.
pub const REPORT_STALE_SHOWN: usize = 3;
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
// instant: each pool, of the day and of the month, at the day's last reading; how long each fuse was paused in the day
// and the day's highest background hour, both counted from the day's readings alone, so `unread`, how long in the day
// the AI source was stale, is time either may have missed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AiMoney {
    pub day: UnixMillis,
    pub day_pools: [(Pool, Read<PoolUse>); 2],
    pub month_pools: [(Pool, Read<PoolUse>); 2],
    pub fuses: [(Provider, Read<Duration>); 2],
    pub background_hour: Read<i64>,
    pub unread: Duration,
}

// The accounts of the report's date: created on it and over the seven days through it, and active on it by product; not
// read while the backend source is not configured or has never been read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Accounts {
    pub created: Count,
    pub week: Week,
    pub active: [(Product, Count); 3],
}

// Windmill One: the accounts paying in production by the build, and the paid periods started and refunded on the date;
// not read while the backend source is not configured or has never been read.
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
// each configured source's stale stretches in it, the earliest first, at most REPORT_STALE_SHOWN and the rest counted.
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
// sample by the build it shows; each source's reading instants from the last before the date or the UTC day began,
// whichever is earlier, through the build; the closed days from six before the date through it; and every alert not
// resolved before the date began.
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
            .chain(&MONTH_POOLS)
            .flat_map(|&pool| [Metric::PoolSpent(pool), Metric::PoolLimit(pool)])
            .collect();
        day.extend(Provider::ALL.map(Metric::FusePaused));
        day.push(Metric::BackgroundHourUsed);
        Self {
            day,
            day_since: utc_day,
            day_until: UnixMillis(utc_day.0 + UTC_DAY_MS + millis(Source::Ai.stale_after())),
            latest: vec![Metric::OnePaying],
            at,
            readings_since: covers.start.min(utc_day),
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
    // reads: a source not configured, or never read, has every number not read.
    pub fn new(
        covers: ReportDay,
        at: UnixMillis,
        configured: &[Source],
        observed: &Observed,
    ) -> Self {
        let reads = |source: Source| {
            configured.contains(&source)
                && observed
                    .readings
                    .iter()
                    .any(|(read, read_at)| *read == source && *read_at <= at)
        };
        Self {
            period: covers.day,
            built_at: at,
            ai: AiMoney::new(at, reads(Source::Ai), observed),
            accounts: Accounts::new(covers.day, reads(Source::Backend), &observed.counts),
            one: WindmillOne::new(covers.day, at, reads(Source::Backend), observed),
            alerts: Alerting::new(covers, at, configured, observed),
        }
    }
}

impl AiMoney {
    fn new(at: UnixMillis, read: bool, observed: &Observed) -> Self {
        let start = utc_day(at);
        let end = UnixMillis(start.0 + UTC_DAY_MS);
        let none = Vec::new();
        let day = if read { &observed.day } else { &none };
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
        let pool_at_end = |pool: Pool| {
            let spent = of_day(Metric::PoolSpent(pool)).last().copied();
            let limits = of_day(Metric::PoolLimit(pool));
            (pool, Read::new(Source::Ai, used(spent, &limits), end))
        };
        let day_pools = DAY_POOLS.map(pool_at_end);
        let month_pools = MONTH_POOLS.map(pool_at_end);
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
        let unread = match read {
            true => Stretch::of(Source::Ai, (start, end), at, &observed.readings)
                .iter()
                .map(|stretch| stretch.until.0 - stretch.from.0)
                .sum(),
            false => 0,
        };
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
            unread: Duration::from_millis(u64::try_from(unread).unwrap_or(0)),
        }
    }
}

impl Accounts {
    fn new(day: Day, read: bool, counts: &[(Day, Sample)]) -> Self {
        if !read {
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
    fn new(day: Day, at: UnixMillis, read: bool, observed: &Observed) -> Self {
        if !read {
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
    fn new(covers: ReportDay, at: UnixMillis, configured: &[Source], observed: &Observed) -> Self {
        let within = |instant: UnixMillis| instant >= covers.start && instant < covers.end;
        let open = |alert: &Alert| alert.resolved_at.is_none_or(|resolved| resolved > at);
        // An alert that opened after the build, while the store was read, belongs to the next report.
        let alerts: Vec<&Alert> = observed
            .alerts
            .iter()
            .filter(|alert| alert.opened_at <= at)
            .collect();
        let opened = alerts
            .iter()
            .filter(|alert| within(alert.opened_at))
            .count();
        let resolved = alerts
            .iter()
            .filter(|alert| alert.resolved_at.is_some_and(within))
            .count();
        let mut seen: Vec<&Alert> = alerts
            .iter()
            .copied()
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
        let mut stale: Vec<Stretch> = Source::ALL
            .into_iter()
            .filter(|source| configured.contains(source))
            .flat_map(|source| {
                Stretch::of(source, (covers.start, covers.end), at, &observed.readings)
            })
            .collect();
        stale.sort_by_key(|stretch| stretch.from);
        Self {
            opened: opened as u64,
            resolved: resolved as u64,
            open: alerts.iter().filter(|alert| open(alert)).count() as u64,
            unlisted: (seen.len() - listed.len()) as u64,
            listed,
            unlisted_stale: stale.len().saturating_sub(REPORT_STALE_SHOWN) as u64,
            stale: stale.into_iter().take(REPORT_STALE_SHOWN).collect(),
        }
    }
}

impl Stretch {
    // The stretches between `within`'s instants, up to `at`, in which `source` was stale, from the instants of its
    // readings: a source with no reading before the first instant is stale from it until its first.
    fn of(
        source: Source,
        (start, end): (UnixMillis, UnixMillis),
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
            Some(&first) if first > start.0 => stale.push((start.0, first)),
            None => stale.push((start.0, at.0)),
            Some(_) => {}
        }
        for pair in instants.windows(2) {
            stale.push((pair[0].saturating_add(stale_after), pair[1]));
        }
        if let Some(&last) = instants.last() {
            stale.push((last.saturating_add(stale_after), at.0));
        }
        let (start, end) = (start.0, end.0.min(at.0));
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

#[cfg(test)]
mod tests {
    use super::{
        Accounts, AiMoney, AlertLine, Alerting, Count, DailyReport, Observed, PoolUse,
        REPORT_ALERTS_SHOWN, Read, ReportDay, Stretch, Week, WindmillOne,
    };
    use crate::{
        Alert, Day, Facts, Firing, Metric, Pool, Product, Provider, RuleId, Sample, Severity,
        Source, UnixMillis,
    };
    use std::time::Duration;

    // Minutes from the first instant of 2026-12-09 UTC, the date each report here covers.
    fn minute(minutes: i64) -> UnixMillis {
        UnixMillis(1_796_774_400_000 + minutes * 60_000)
    }

    fn covers() -> ReportDay {
        ReportDay {
            day: Day(20_796),
            start: minute(0),
            end: minute(24 * 60),
        }
    }

    fn read(minutes: i64, metric: Metric, value: i64) -> (UnixMillis, Sample) {
        (minute(minutes), Sample { metric, value })
    }

    fn counted(day: i32, metric: Metric, value: i64) -> (Day, Sample) {
        (Day(day), Sample { metric, value })
    }

    // A source's readings each `step` minutes from `from` through `until`.
    fn readings(source: Source, from: i64, until: i64, step: usize) -> Vec<(Source, UnixMillis)> {
        (from..=until)
            .step_by(step)
            .map(|minutes| (source, minute(minutes)))
            .collect()
    }

    fn alert(
        rule: &str,
        subject: Metric,
        peak: Severity,
        opened: i64,
        resolved: Option<i64>,
    ) -> Alert {
        Alert {
            rule: RuleId::new(rule).unwrap(),
            subject,
            opened_at: minute(opened),
            changed_at: minute(resolved.unwrap_or(opened)),
            firing: Firing::new(peak, Facts::Flag, minute(opened)),
            peak,
            acknowledged: None,
            resolved_at: resolved.map(minute),
            sent: None,
        }
    }

    fn line(
        rule: &str,
        subject: Metric,
        peak: Severity,
        opened: i64,
        resolved: Option<i64>,
    ) -> AlertLine {
        AlertLine {
            rule: RuleId::new(rule).unwrap(),
            subject,
            peak,
            opened_at: minute(opened),
            resolved_at: resolved.map(minute),
        }
    }

    // A whole day of both sources, read without a gap through the build at 09:00 the next morning.
    fn a_whole_day() -> Observed {
        let mut both = readings(Source::Ai, -5, 33 * 60, 5);
        both.extend(readings(Source::Backend, -15, 33 * 60, 15));
        Observed {
            day: vec![
                read(600, Metric::PoolSpent(Pool::FreeDay), 500_000_000),
                read(600, Metric::FusePaused(Provider::Anthropic), 1),
                read(600, Metric::BackgroundHourUsed, 300_000_000),
                read(605, Metric::FusePaused(Provider::Anthropic), 1),
                read(610, Metric::FusePaused(Provider::Anthropic), 0),
                read(700, Metric::BackgroundHourUsed, 900_000_000),
                read(1435, Metric::PoolSpent(Pool::FreeDay), 1_250_000_000),
                read(1435, Metric::PoolLimit(Pool::FreeDay), 5_000_000_000),
                read(1435, Metric::PoolSpent(Pool::BackgroundDay), 2_000_000_000),
                read(1430, Metric::PoolLimit(Pool::BackgroundDay), 3_000_000_000),
                read(1435, Metric::FusePaused(Provider::Anthropic), 0),
                read(1435, Metric::FusePaused(Provider::OpenAi), 0),
                read(1435, Metric::BackgroundHourUsed, 100_000_000),
                read(1435, Metric::PoolSpent(Pool::FreeMonth), 30_000_000_000),
                read(1435, Metric::PoolLimit(Pool::FreeMonth), 100_000_000_000),
                read(
                    1435,
                    Metric::PoolSpent(Pool::BackgroundMonth),
                    4_000_000_000,
                ),
                read(
                    1435,
                    Metric::PoolLimit(Pool::BackgroundMonth),
                    50_000_000_000,
                ),
                read(1442, Metric::PoolSpent(Pool::FreeMonth), 31_000_000_000),
            ],
            latest: vec![read(1975, Metric::OnePaying, 3)],
            readings: both,
            counts: [
                counted(20_789, Metric::AccountsCreated, 100),
                counted(20_790, Metric::AccountsCreated, 1),
                counted(20_791, Metric::AccountsCreated, 2),
                counted(20_792, Metric::AccountsCreated, 3),
                counted(20_793, Metric::AccountsCreated, 4),
                counted(20_794, Metric::AccountsCreated, 5),
                counted(20_795, Metric::AccountsCreated, 6),
                counted(20_796, Metric::AccountsCreated, 7),
                counted(20_796, Metric::AccountsActive(Product::Roadmap), 4),
                counted(20_796, Metric::AccountsActive(Product::Journal), 2),
                counted(20_796, Metric::AccountsActive(Product::Gym), 5),
                counted(20_795, Metric::AccountsActive(Product::Gym), 9),
                counted(20_796, Metric::OnePeriodsStarted, 1),
                counted(20_796, Metric::OnePeriodsRefunded, 0),
            ]
            .into(),
            alerts: vec![
                alert(
                    "ai.free_day.level",
                    Metric::PoolSpent(Pool::FreeDay),
                    Severity::Warning,
                    600,
                    Some(700),
                ),
                alert(
                    "ai.fuse",
                    Metric::FusePaused(Provider::Anthropic),
                    Severity::Critical,
                    -100,
                    None,
                ),
                alert(
                    "ai.fuse",
                    Metric::FusePaused(Provider::OpenAi),
                    Severity::Warning,
                    -300,
                    Some(-200),
                ),
                alert(
                    "backend.events.none",
                    Metric::Unknown,
                    Severity::Warning,
                    1500,
                    None,
                ),
                alert(
                    "ai.free_month.runway",
                    Metric::PoolSpent(Pool::FreeMonth),
                    Severity::Warning,
                    1981,
                    None,
                ),
            ],
        }
    }

    #[test]
    fn a_whole_report_shows_each_number_of_its_date_and_lists_the_alerts_it_saw() {
        let report = DailyReport::new(
            covers(),
            minute(33 * 60),
            &[Source::Ai, Source::Backend],
            &a_whole_day(),
        );

        assert_eq!(
            report,
            DailyReport {
                period: Day(20_796),
                built_at: minute(33 * 60),
                ai: AiMoney {
                    day: minute(0),
                    day_pools: [
                        (
                            Pool::FreeDay,
                            Read::Current(PoolUse {
                                spent: 1_250_000_000,
                                limit: Some(5_000_000_000)
                            })
                        ),
                        (
                            Pool::BackgroundDay,
                            Read::Current(PoolUse {
                                spent: 2_000_000_000,
                                limit: None
                            })
                        ),
                    ],
                    month_pools: [
                        (
                            Pool::FreeMonth,
                            Read::Current(PoolUse {
                                spent: 30_000_000_000,
                                limit: Some(100_000_000_000)
                            })
                        ),
                        (
                            Pool::BackgroundMonth,
                            Read::Current(PoolUse {
                                spent: 4_000_000_000,
                                limit: Some(50_000_000_000)
                            })
                        ),
                    ],
                    fuses: [
                        (
                            Provider::Anthropic,
                            Read::Current(Duration::from_secs(10 * 60))
                        ),
                        (Provider::OpenAi, Read::Current(Duration::ZERO)),
                    ],
                    background_hour: Read::Current(900_000_000),
                    unread: Duration::ZERO,
                },
                accounts: Accounts {
                    created: Count::Counted(7),
                    week: Week::Counted { sum: 28, days: 7 },
                    active: [
                        (Product::Roadmap, Count::Counted(4)),
                        (Product::Journal, Count::Counted(2)),
                        (Product::Gym, Count::Counted(5)),
                    ],
                },
                one: WindmillOne {
                    paying: Read::Current(3),
                    started: Count::Counted(1),
                    refunded: Count::Counted(0),
                },
                alerts: Alerting {
                    opened: 1,
                    resolved: 1,
                    open: 2,
                    listed: vec![
                        line(
                            "ai.fuse",
                            Metric::FusePaused(Provider::Anthropic),
                            Severity::Critical,
                            -100,
                            None
                        ),
                        line(
                            "ai.free_day.level",
                            Metric::PoolSpent(Pool::FreeDay),
                            Severity::Warning,
                            600,
                            Some(700)
                        ),
                        line(
                            "backend.events.none",
                            Metric::Unknown,
                            Severity::Warning,
                            1500,
                            None
                        ),
                    ],
                    unlisted: 0,
                    stale: Vec::new(),
                    unlisted_stale: 0,
                },
            }
        );
    }

    #[test]
    fn an_ai_source_stale_for_the_end_of_the_day_shows_each_number_of_the_day_with_its_last_reading_and_the_time_unread()
     {
        let mut readings = readings(Source::Ai, -5, 1200, 5);
        readings.extend([(Source::Ai, minute(1975)), (Source::Ai, minute(1980))]);
        let observed = Observed {
            day: vec![
                read(1200, Metric::PoolSpent(Pool::FreeDay), 1_000_000_000),
                read(1200, Metric::PoolLimit(Pool::FreeDay), 5_000_000_000),
                read(1200, Metric::PoolSpent(Pool::BackgroundDay), 0),
                read(1200, Metric::FusePaused(Provider::Anthropic), 0),
                read(1200, Metric::FusePaused(Provider::OpenAi), 1),
                read(1200, Metric::BackgroundHourUsed, 50_000_000),
                read(1200, Metric::PoolSpent(Pool::FreeMonth), 20_000_000_000),
                read(1200, Metric::PoolLimit(Pool::FreeMonth), 100_000_000_000),
                read(
                    1200,
                    Metric::PoolSpent(Pool::BackgroundMonth),
                    7_000_000_000,
                ),
            ],
            readings,
            ..Observed::default()
        };

        let report = DailyReport::new(covers(), minute(33 * 60), &[Source::Ai], &observed);

        assert_eq!(
            report.ai,
            AiMoney {
                day: minute(0),
                day_pools: [
                    (
                        Pool::FreeDay,
                        Read::Stale {
                            value: PoolUse {
                                spent: 1_000_000_000,
                                limit: Some(5_000_000_000)
                            },
                            read_at: minute(1200)
                        }
                    ),
                    (
                        Pool::BackgroundDay,
                        Read::Stale {
                            value: PoolUse {
                                spent: 0,
                                limit: None
                            },
                            read_at: minute(1200)
                        }
                    ),
                ],
                month_pools: [
                    (
                        Pool::FreeMonth,
                        Read::Stale {
                            value: PoolUse {
                                spent: 20_000_000_000,
                                limit: Some(100_000_000_000)
                            },
                            read_at: minute(1200)
                        }
                    ),
                    (
                        Pool::BackgroundMonth,
                        Read::Stale {
                            value: PoolUse {
                                spent: 7_000_000_000,
                                limit: None
                            },
                            read_at: minute(1200)
                        }
                    ),
                ],
                fuses: [
                    (
                        Provider::Anthropic,
                        Read::Stale {
                            value: Duration::ZERO,
                            read_at: minute(1200)
                        }
                    ),
                    (
                        Provider::OpenAi,
                        Read::Stale {
                            value: Duration::from_secs(10 * 60),
                            read_at: minute(1200)
                        }
                    ),
                ],
                background_hour: Read::Stale {
                    value: 50_000_000,
                    read_at: minute(1200)
                },
                unread: Duration::from_secs(230 * 60),
            }
        );
        assert_eq!(
            report.alerts.stale,
            [Stretch {
                source: Source::Ai,
                from: minute(1210),
                until: minute(24 * 60)
            }]
        );
    }

    #[test]
    fn a_day_the_backend_has_not_counted_says_so_and_the_week_sums_the_days_it_has() {
        let observed = Observed {
            latest: vec![read(1860, Metric::OnePaying, 3)],
            readings: readings(Source::Backend, -15, 1860, 15),
            counts: vec![
                counted(20_789, Metric::AccountsCreated, 100),
                counted(20_790, Metric::AccountsCreated, 1),
                counted(20_791, Metric::AccountsCreated, 2),
                counted(20_792, Metric::AccountsCreated, 3),
                counted(20_794, Metric::AccountsCreated, 5),
                counted(20_795, Metric::AccountsCreated, 6),
                counted(20_795, Metric::OnePeriodsStarted, 2),
            ],
            ..Observed::default()
        };

        let report = DailyReport::new(covers(), minute(33 * 60), &[Source::Backend], &observed);

        assert_eq!(
            (report.accounts, report.one),
            (
                Accounts {
                    created: Count::NotCounted,
                    week: Week::Counted { sum: 17, days: 5 },
                    active: [
                        (Product::Roadmap, Count::NotCounted),
                        (Product::Journal, Count::NotCounted),
                        (Product::Gym, Count::NotCounted),
                    ],
                },
                WindmillOne {
                    paying: Read::Stale {
                        value: 3,
                        read_at: minute(1860)
                    },
                    started: Count::NotCounted,
                    refunded: Count::NotCounted,
                }
            )
        );
    }

    #[test]
    fn every_number_of_a_source_not_configured_is_not_read_and_it_has_no_stale_stretch() {
        let observed = Observed {
            readings: Vec::new(),
            ..a_whole_day()
        };

        let report = DailyReport::new(covers(), minute(33 * 60), &[], &observed);

        assert_eq!(
            (report.ai, report.accounts, report.one, report.alerts.stale),
            (
                AiMoney {
                    day: minute(0),
                    day_pools: [
                        (Pool::FreeDay, Read::NotRead),
                        (Pool::BackgroundDay, Read::NotRead)
                    ],
                    month_pools: [
                        (Pool::FreeMonth, Read::NotRead),
                        (Pool::BackgroundMonth, Read::NotRead)
                    ],
                    fuses: [
                        (Provider::Anthropic, Read::NotRead),
                        (Provider::OpenAi, Read::NotRead)
                    ],
                    background_hour: Read::NotRead,
                    unread: Duration::ZERO,
                },
                Accounts {
                    created: Count::NotRead,
                    week: Week::NotRead,
                    active: [
                        (Product::Roadmap, Count::NotRead),
                        (Product::Journal, Count::NotRead),
                        (Product::Gym, Count::NotRead),
                    ],
                },
                WindmillOne {
                    paying: Read::NotRead,
                    started: Count::NotRead,
                    refunded: Count::NotRead
                },
                Vec::new(),
            )
        );
    }

    #[test]
    fn a_fuse_is_paused_for_the_time_to_each_next_reading_while_up_at_most_stale_after_and_never_past_the_day()
     {
        let observed = Observed {
            day: vec![
                read(0, Metric::FusePaused(Provider::Anthropic), 1),
                read(5, Metric::FusePaused(Provider::Anthropic), 1),
                read(60, Metric::FusePaused(Provider::Anthropic), 0),
                read(600, Metric::FusePaused(Provider::Anthropic), 1),
                read(602, Metric::FusePaused(Provider::Anthropic), 0),
                read(1435, Metric::FusePaused(Provider::Anthropic), 1),
                read(1442, Metric::FusePaused(Provider::Anthropic), 1),
            ],
            readings: readings(Source::Ai, -5, 33 * 60, 5),
            ..Observed::default()
        };

        let report = DailyReport::new(covers(), minute(33 * 60), &[Source::Ai], &observed);

        assert_eq!(
            report.ai.fuses,
            [
                (
                    Provider::Anthropic,
                    Read::Current(Duration::from_secs((5 + 10 + 2 + 5) * 60))
                ),
                (Provider::OpenAi, Read::NotRead),
            ]
        );
    }

    #[test]
    fn the_alert_list_shows_the_earliest_opened_up_to_its_bound_and_counts_the_rest() {
        let alerts = (0..25)
            .rev()
            .map(|index| {
                alert(
                    "ai.fuse",
                    Metric::FusePaused(Provider::OpenAi),
                    Severity::Warning,
                    index,
                    Some(100 + index),
                )
            })
            .collect();
        let observed = Observed {
            alerts,
            ..Observed::default()
        };

        let report = DailyReport::new(covers(), minute(33 * 60), &[], &observed);

        assert_eq!(
            report.alerts,
            Alerting {
                opened: 25,
                resolved: 25,
                open: 0,
                listed: (0..REPORT_ALERTS_SHOWN as i64)
                    .map(|index| {
                        line(
                            "ai.fuse",
                            Metric::FusePaused(Provider::OpenAi),
                            Severity::Warning,
                            index,
                            Some(100 + index),
                        )
                    })
                    .collect(),
                unlisted: 5,
                stale: Vec::new(),
                unlisted_stale: 0,
            }
        );
    }

    #[test]
    fn a_source_is_stale_from_a_readings_stale_after_until_its_next_reading_or_the_build_within_the_date()
     {
        let observed = Observed {
            readings: vec![
                (Source::Ai, minute(-60)),
                (Source::Ai, minute(360)),
                (Source::Ai, minute(365)),
                (Source::Backend, minute(-30)),
                (Source::Backend, minute(1980)),
            ],
            ..Observed::default()
        };

        let report = DailyReport::new(
            covers(),
            minute(33 * 60),
            &[Source::Ai, Source::Backend],
            &observed,
        );

        assert_eq!(
            (report.alerts.stale, report.alerts.unlisted_stale),
            (
                vec![
                    Stretch {
                        source: Source::Ai,
                        from: minute(0),
                        until: minute(360)
                    },
                    Stretch {
                        source: Source::Backend,
                        from: minute(30),
                        until: minute(24 * 60)
                    },
                    Stretch {
                        source: Source::Ai,
                        from: minute(375),
                        until: minute(24 * 60)
                    },
                ],
                0
            )
        );
    }

    #[test]
    fn the_paused_time_and_the_peak_carry_the_time_the_ai_was_unread_in_its_utc_day_though_the_owners_date_missed_it()
     {
        let mut day = Vec::new();
        let mut readings = Vec::new();
        for at in (-5..=38 * 60).filter(|at| !(30..270).contains(at)) {
            readings.push((Source::Ai, minute(at)));
            if (0..24 * 60).contains(&at) {
                let paused = i64::from((20..300).contains(&at));
                day.push(read(at, Metric::FusePaused(Provider::Anthropic), paused));
                day.push(read(at, Metric::BackgroundHourUsed, 1_000_000_000));
            }
        }
        let west = ReportDay {
            day: Day(20_796),
            start: minute(5 * 60),
            end: minute(29 * 60),
        };
        let observed = Observed {
            day,
            readings,
            ..Observed::default()
        };

        let report = DailyReport::new(west, minute(38 * 60), &[Source::Ai], &observed);

        assert_eq!(
            (
                report.ai.fuses[0],
                report.ai.background_hour,
                report.ai.unread,
                report.alerts.stale
            ),
            (
                (
                    Provider::Anthropic,
                    Read::Current(Duration::from_secs((9 + 10 + 30) * 60))
                ),
                Read::Current(1_000_000_000),
                Duration::from_secs((270 - 39) * 60),
                Vec::new()
            )
        );
    }

    #[test]
    fn a_month_pool_shows_its_last_reading_of_the_utc_day_and_never_one_of_the_next_month() {
        let observed = Observed {
            day: vec![
                read(1439, Metric::PoolSpent(Pool::FreeMonth), 99_000_000_000),
                read(1439, Metric::PoolLimit(Pool::FreeMonth), 100_000_000_000),
                read(1445, Metric::PoolSpent(Pool::FreeMonth), 500_000_000),
                read(1445, Metric::PoolLimit(Pool::FreeMonth), 100_000_000_000),
            ],
            readings: readings(Source::Ai, -5, 33 * 60, 1),
            ..Observed::default()
        };

        let report = DailyReport::new(covers(), minute(33 * 60), &[Source::Ai], &observed);

        assert_eq!(
            report.ai.month_pools,
            [
                (
                    Pool::FreeMonth,
                    Read::Current(PoolUse {
                        spent: 99_000_000_000,
                        limit: Some(100_000_000_000)
                    })
                ),
                (Pool::BackgroundMonth, Read::NotRead),
            ]
        );
    }

    #[test]
    fn every_number_of_a_configured_source_never_read_is_not_read_and_it_is_stale_all_date() {
        let observed = Observed {
            counts: vec![counted(20_796, Metric::AccountsCreated, 5)],
            ..Observed::default()
        };

        let report = DailyReport::new(covers(), minute(33 * 60), &[Source::Backend], &observed);

        assert_eq!(
            (report.accounts, report.one, report.alerts.stale),
            (
                Accounts {
                    created: Count::NotRead,
                    week: Week::NotRead,
                    active: [
                        (Product::Roadmap, Count::NotRead),
                        (Product::Journal, Count::NotRead),
                        (Product::Gym, Count::NotRead),
                    ],
                },
                WindmillOne {
                    paying: Read::NotRead,
                    started: Count::NotRead,
                    refunded: Count::NotRead
                },
                vec![Stretch {
                    source: Source::Backend,
                    from: minute(0),
                    until: minute(24 * 60)
                }],
            )
        );
    }

    #[test]
    fn a_source_never_read_is_stale_all_date_and_the_stale_list_shows_up_to_its_bound() {
        let observed = Observed {
            readings: (0..8).map(|hour| (Source::Ai, minute(hour * 60))).collect(),
            ..Observed::default()
        };

        let report = DailyReport::new(
            covers(),
            minute(33 * 60),
            &[Source::Ai, Source::Backend],
            &observed,
        );

        assert_eq!(
            (report.alerts.stale, report.alerts.unlisted_stale),
            (
                vec![
                    Stretch {
                        source: Source::Backend,
                        from: minute(0),
                        until: minute(24 * 60)
                    },
                    Stretch {
                        source: Source::Ai,
                        from: minute(10),
                        until: minute(60)
                    },
                    Stretch {
                        source: Source::Ai,
                        from: minute(70),
                        until: minute(120)
                    },
                ],
                6
            )
        );
    }
}

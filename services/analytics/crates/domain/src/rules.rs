use crate::{
    Alert, AlertId, BACKEND_READ_EVERY, DAY_SETTLE, Metric, Pool, ReadState, Sample, Source, Unit,
    UnixMillis,
};
use std::collections::{HashMap, HashSet};
use std::time::Duration;

// Readings in a row before an alert's severity falls or it clears (spec §13).
pub const CLEAR_AFTER: u8 = 3;
// Percentage points a level falls below a share before that share stops holding its alert (spec §13).
pub const LEVEL_MARGIN: u8 = 5;
// AI_READ_EVERY (spec §13): how often the AI source is read.
pub const AI_READ_EVERY: Duration = Duration::from_secs(60);
// A runway allows no gap over a tenth of its window, so a window shorter than ten readings could never be judged.
pub const SHORTEST_RUNWAY_WINDOW: Duration = Duration::from_secs(10 * AI_READ_EVERY.as_secs());
// FLAG_TOLERANCE (spec §13): how far short of its duration a flag may have been up and still hold for it. Readings are
// stamped by the wall clock, so two a period apart may fall a millisecond short; flags are the AI source's alone.
pub const FLAG_TOLERANCE: Duration = Duration::from_secs(AI_READ_EVERY.as_secs() / 2);
// DAY_COUNT_LAG (spec §13): a closed day's count stands at its day's close and is first read by the first backend reading
// DAY_SETTLE after it, so a count's window over such a metric must be longer, or it could pass before any reading holds it.
pub const DAY_COUNT_LAG: Duration =
    Duration::from_secs(DAY_SETTLE.as_secs() + BACKEND_READ_EVERY.as_secs());

// How loud an alert is (spec D-7), in rising order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    Warning,
    Critical,
}

impl Severity {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Warning => "warning",
            Self::Critical => "critical",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        [Self::Warning, Self::Critical]
            .into_iter()
            .find(|severity| severity.as_str() == name)
    }
}

// 1 to 64 lowercase letters, digits, `.` or `_`, so a rule's id is safe in a log line and a message.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RuleId(String);

impl RuleId {
    pub fn new(id: &str) -> Option<Self> {
        let allowed =
            |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"._".contains(&byte);
        (!id.is_empty() && id.len() <= 64 && id.bytes().all(allowed)).then(|| Self(id.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

// A level's shares of its limit in whole percent, each above LEVEL_MARGIN and at most 100, warning below critical.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shares {
    warning: Option<u8>,
    critical: Option<u8>,
}

impl Shares {
    pub fn new(warning: Option<u8>, critical: Option<u8>) -> Option<Self> {
        let fits =
            |share: Option<u8>| share.is_none_or(|share| share > LEVEL_MARGIN && share <= 100);
        let ordered = match (warning, critical) {
            (None, None) => false,
            (Some(warning), Some(critical)) => warning < critical,
            _ => true,
        };
        (fits(warning) && fits(critical) && ordered).then_some(Self { warning, critical })
    }

    pub fn of(self, severity: Severity) -> Option<u8> {
        match severity {
            Severity::Warning => self.warning,
            Severity::Critical => self.critical,
        }
    }

    fn lowest(self) -> Severity {
        if self.warning.is_some() {
            return Severity::Warning;
        }
        Severity::Critical
    }

    // The highest share `used` reaches, judged as the AI service judges its own thresholds (ai-service.md §5.7).
    fn reached(self, used: i128, limit: i128) -> Option<Severity> {
        [Severity::Critical, Severity::Warning]
            .into_iter()
            .find(|severity| {
                self.of(*severity)
                    .is_some_and(|share| used * 100 >= limit * i128::from(share))
            })
    }

    // Whether `used` lies less than LEVEL_MARGIN below `severity`'s share, which then still holds an open alert.
    fn holds(self, severity: Severity, used: i128, limit: i128) -> bool {
        self.of(severity)
            .is_some_and(|share| used * 100 > limit * i128::from(share - LEVEL_MARGIN))
    }
}

// What a rule checks, with its numbers (spec §5.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Level {
        shares: Shares,
    },
    Runway {
        window: Duration,
        lead: Duration,
        severity: Severity,
    },
    Flag {
        duration: Duration,
        severity: Severity,
    },
    Count {
        window: Duration,
        reaches: i64,
        severity: Severity,
    },
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Level { .. } => "level",
            Self::Runway { .. } => "runway",
            Self::Flag { .. } => "flag",
            Self::Count { .. } => "count",
        }
    }

    // `one.paying` counts accounts at an instant, not things that happened, so no window sums it.
    fn watches(self, metric: Metric) -> bool {
        match self {
            Self::Level { .. } | Self::Runway { .. } => matches!(metric, Metric::PoolSpent(_)),
            Self::Flag { .. } => metric.unit() == Some(Unit::Flag),
            Self::Count { .. } => metric.unit() == Some(Unit::Count) && metric != Metric::OnePaying,
        }
    }
}

// Why a rule cannot be made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unfit {
    // No subject, subjects of two metrics, or one its kind does not watch.
    Metric,
    // A runway whose window is shorter than SHORTEST_RUNWAY_WINDOW.
    RunwayWindow,
    // A count of a metric counted by closed day whose window is not longer than DAY_COUNT_LAG.
    DayCountWindow,
}

// One entry of the rules file, watching each of its subjects, all of one metric, through an alert of its own (INV-7).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rule {
    id: RuleId,
    kind: Kind,
    subjects: Vec<Metric>,
    source: Source,
}

impl Rule {
    // Its subjects are all of one metric, each one its kind watches: a level or a runway its pool's spent.
    pub fn new(id: RuleId, kind: Kind, subjects: Vec<Metric>) -> Result<Self, Unfit> {
        let first = *subjects.first().ok_or(Unfit::Metric)?;
        let fits = subjects
            .iter()
            .all(|subject| subject.key() == first.key() && kind.watches(*subject));
        if !fits {
            return Err(Unfit::Metric);
        }
        if matches!(kind, Kind::Runway { window, .. } if window < SHORTEST_RUNWAY_WINDOW) {
            return Err(Unfit::RunwayWindow);
        }
        if matches!(kind, Kind::Count { window, .. } if first.counts_a_day() && window <= DAY_COUNT_LAG)
        {
            return Err(Unfit::DayCountWindow);
        }
        let source = first.source().ok_or(Unfit::Metric)?;
        Ok(Self {
            id,
            kind,
            subjects,
            source,
        })
    }

    pub fn id(&self) -> &RuleId {
        &self.id
    }

    pub fn kind(&self) -> Kind {
        self.kind
    }

    pub fn subjects(&self) -> &[Metric] {
        &self.subjects
    }

    // The source after each of whose readings the rule is evaluated.
    pub fn source(&self) -> Source {
        self.source
    }

    // A source that is not stale was read within its STALE_AFTER, so each lookback reaches back to its latest reading.
    pub fn reads(&self, subject: Metric, now: UnixMillis) -> Reads {
        let stale = self.source.stale_after();
        let (metrics, lookback) = match (self.kind, subject) {
            (Kind::Level { .. }, Metric::PoolSpent(pool)) => (
                vec![
                    Metric::PoolSpent(pool),
                    Metric::PoolHeld(pool),
                    Metric::PoolLimit(pool),
                    Metric::PoolResetsAt(pool),
                ],
                stale,
            ),
            (Kind::Runway { window, .. }, Metric::PoolSpent(pool)) => (
                vec![
                    Metric::PoolSpent(pool),
                    Metric::PoolLimit(pool),
                    Metric::PoolResetsAt(pool),
                ],
                window.max(stale),
            ),
            (Kind::Flag { duration, .. }, flag) => (vec![flag], duration + stale),
            (Kind::Count { window, .. }, count) => (vec![count], window),
            (Kind::Level { .. } | Kind::Runway { .. }, _) => (vec![], Duration::ZERO),
        };
        let since = i128::from(now.0) - millis(lookback);
        Reads {
            metrics,
            since: UnixMillis(i64::try_from(since).unwrap_or(i64::MIN)),
        }
    }

    // Whether the alert is this rule's: its id, one of its subjects, and facts of its kind. A rule whose subjects or
    // kind changed in the file no longer watches the alerts it opened before.
    pub fn watches(&self, alert: &Alert) -> bool {
        let kind = matches!(
            (self.kind, alert.firing.facts),
            (Kind::Level { .. }, Facts::Level { .. })
                | (Kind::Runway { .. }, Facts::Runway { .. })
                | (Kind::Flag { .. }, Facts::Flag)
                | (Kind::Count { .. }, Facts::Count { .. })
        );
        alert.rule == self.id && self.subjects.contains(&alert.subject) && kind
    }

    // `open` is how the subject's open alert last fired; a stale source answers unknown (spec §5.2).
    pub fn evaluate(
        &self,
        subject: Metric,
        history: &History,
        now: UnixMillis,
        open: Option<&Firing>,
    ) -> Verdict {
        let Some(at) = history.current(now) else {
            return Verdict::Unknown;
        };
        // Level, runway and flag count readings toward CLEAR_AFTER, so the reading an open firing judged is not judged
        // again.
        let counts_readings = matches!(
            self.kind,
            Kind::Level { .. } | Kind::Runway { .. } | Kind::Flag { .. }
        );
        if let Some(open) = open.filter(|open| counts_readings && open.read_at == at) {
            return Verdict::Firing(*open);
        }
        let evaluation = Evaluation {
            history,
            now,
            at,
            open,
        };
        match (self.kind, subject) {
            (Kind::Level { shares }, Metric::PoolSpent(pool)) => evaluation.level(shares, pool),
            (
                Kind::Runway {
                    window,
                    lead,
                    severity,
                },
                Metric::PoolSpent(pool),
            ) => evaluation.runway(window, lead, severity, pool),
            (Kind::Flag { duration, severity }, flag) => evaluation.flag(duration, severity, flag),
            (
                Kind::Count {
                    window,
                    reaches,
                    severity,
                },
                count,
            ) => evaluation.count(window, reaches, severity, count),
            (Kind::Level { .. } | Kind::Runway { .. }, _) => Verdict::Unknown,
        }
    }
}

// The rules file's rules, each id once.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rules(Vec<Rule>);

impl Rules {
    // Err holds the position of the first rule whose id an earlier rule holds.
    pub fn new(rules: Vec<Rule>) -> Result<Self, usize> {
        let mut ids = HashSet::new();
        if let Some(index) = rules.iter().position(|rule| !ids.insert(&rule.id)) {
            return Err(index);
        }
        Ok(Self(rules))
    }

    pub fn all(&self) -> &[Rule] {
        &self.0
    }

    // The rules judged after each reading of `source`.
    pub fn of(&self, source: Source) -> impl Iterator<Item = &Rule> {
        self.0.iter().filter(move |rule| rule.source == source)
    }

    // What judging every rule of `source` at `now` reads: each metric any of them reads, from the earliest lookback.
    pub fn reads(&self, source: Source, now: UnixMillis) -> Reads {
        let mut reads = Reads {
            metrics: Vec::new(),
            since: now,
        };
        for rule in self.of(source) {
            for &subject in &rule.subjects {
                let read = rule.reads(subject, now);
                reads.since = reads.since.min(read.since);
                for metric in read.metrics {
                    if !reads.metrics.contains(&metric) {
                        reads.metrics.push(metric);
                    }
                }
            }
        }
        reads
    }

    // Each open alert no rule watches any more, resolved at `now`: its rule left the file, or no longer watches its
    // subject, or is of another kind.
    pub fn retire(&self, open: &[(AlertId, Alert)], now: UnixMillis) -> Vec<(AlertId, Alert)> {
        open.iter()
            .filter(|(_, alert)| !self.0.iter().any(|rule| rule.watches(alert)))
            .map(|(id, alert)| {
                let mut alert = alert.clone();
                alert.update(Verdict::Clear, now);
                (*id, alert)
            })
            .collect()
    }
}

// The metrics an evaluation reads, from `since` on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reads {
    pub metrics: Vec<Metric>,
    pub since: UnixMillis,
}

// The samples of `Reads`, each at its reading's instant or, for a closed day's count, its day's close, and their source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct History {
    read: ReadState,
    series: HashMap<Metric, Vec<(UnixMillis, i64)>>,
}

impl History {
    pub fn new(read: ReadState, samples: impl IntoIterator<Item = (UnixMillis, Sample)>) -> Self {
        let mut series: HashMap<Metric, Vec<(UnixMillis, i64)>> = HashMap::new();
        for (at, sample) in samples {
            series
                .entry(sample.metric)
                .or_default()
                .push((at, sample.value));
        }
        for points in series.values_mut() {
            points.sort_by_key(|(at, _)| *at);
        }
        Self { read, series }
    }

    // The instant of the source's last reading that succeeded, unless the source is stale.
    fn current(&self, now: UnixMillis) -> Option<UnixMillis> {
        if self.read.stale(now) {
            return None;
        }
        self.read.last_ok
    }

    fn series(&self, metric: Metric) -> &[(UnixMillis, i64)] {
        self.series.get(&metric).map_or(&[], Vec::as_slice)
    }

    fn value(&self, metric: Metric, at: UnixMillis) -> Option<i64> {
        let points = self.series(metric);
        let index = points
            .binary_search_by_key(&at, |(sampled, _)| *sampled)
            .ok()?;
        Some(points[index].1)
    }
}

// What a rule answers for one subject (spec D-5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Firing(Firing),
    Clear,
    Unknown,
}

// The severity a rule holds its alert at, the reading it judged, and the readings in a row toward CLEAR_AFTER.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Firing {
    pub severity: Severity,
    pub facts: Facts,
    pub read_at: UnixMillis,
    pub lower: u8,
    pub clear: u8,
}

impl Firing {
    pub fn new(severity: Severity, facts: Facts, read_at: UnixMillis) -> Self {
        Self {
            severity,
            facts,
            read_at,
            lower: 0,
            clear: 0,
        }
    }
}

// What a firing rule read, in its metrics' units: money in nano-USD, instants in milliseconds since the epoch, counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Facts {
    Level {
        spent: i64,
        held: i64,
        limit: i64,
        resets_at: UnixMillis,
    },
    Runway {
        spent: i64,
        limit: i64,
        resets_at: UnixMillis,
        reaches_at: Option<UnixMillis>,
    },
    Flag,
    Count {
        counted: i64,
    },
}

impl Facts {
    fn resets_at(self) -> Option<UnixMillis> {
        match self {
            Self::Level { resets_at, .. } | Self::Runway { resets_at, .. } => Some(resets_at),
            Self::Flag | Self::Count { .. } => None,
        }
    }
}

fn millis(span: Duration) -> i128 {
    i128::try_from(span.as_millis()).unwrap_or(i128::MAX)
}

// One evaluation of one subject: what it reads, at `now`, of a source last read at `at`.
struct Evaluation<'a> {
    history: &'a History,
    now: UnixMillis,
    at: UnixMillis,
    open: Option<&'a Firing>,
}

impl Evaluation<'_> {
    fn read(&self, metric: Metric) -> Option<i64> {
        self.history.value(metric, self.at)
    }

    // A reading at or past the end of the period the open alert fired in is of a later period: the pool has reset.
    fn reset(&self) -> bool {
        self.open
            .and_then(|firing| firing.facts.resets_at())
            .is_some_and(|end| self.at >= end)
    }

    fn level(&self, shares: Shares, pool: Pool) -> Verdict {
        let (Some(spent), Some(held)) = (
            self.read(Metric::PoolSpent(pool)),
            self.read(Metric::PoolHeld(pool)),
        ) else {
            return Verdict::Unknown;
        };
        if self.reset() {
            return Verdict::Clear;
        }
        let (Some(limit), Some(resets_at)) = (
            self.read(Metric::PoolLimit(pool)),
            self.read(Metric::PoolResetsAt(pool)),
        ) else {
            return Verdict::Clear;
        };
        let used = i128::from(spent) + i128::from(held);
        let facts = Facts::Level {
            spent,
            held,
            limit,
            resets_at: UnixMillis(resets_at),
        };
        let limit = i128::from(limit);
        let reached = shares.reached(used, limit);
        let Some(open) = self.open else {
            return reached.map_or(Verdict::Clear, |severity| {
                Verdict::Firing(Firing::new(severity, facts, self.at))
            });
        };
        if let Some(severity) = reached.filter(|severity| *severity > open.severity) {
            return Verdict::Firing(Firing::new(severity, facts, self.at));
        }
        if shares.holds(open.severity, used, limit) {
            return Verdict::Firing(Firing::new(open.severity, facts, self.at));
        }
        let lower = open.lower.saturating_add(1);
        let clear = match shares.holds(shares.lowest(), used, limit) {
            true => 0,
            false => open.clear.saturating_add(1),
        };
        if clear >= CLEAR_AFTER {
            return Verdict::Clear;
        }
        if lower >= CLEAR_AFTER {
            // Below warning's share it clears instead, so a fall is to warning and counts on toward the clear.
            return Verdict::Firing(Firing {
                severity: Severity::Warning,
                facts,
                read_at: self.at,
                lower: clear,
                clear,
            });
        }
        Verdict::Firing(Firing {
            severity: open.severity,
            facts,
            read_at: self.at,
            lower,
            clear,
        })
    }

    fn runway(&self, window: Duration, lead: Duration, severity: Severity, pool: Pool) -> Verdict {
        let Some(spent) = self.read(Metric::PoolSpent(pool)) else {
            return Verdict::Unknown;
        };
        if self.reset() {
            return Verdict::Clear;
        }
        let (Some(limit), Some(resets_at)) = (
            self.read(Metric::PoolLimit(pool)),
            self.read(Metric::PoolResetsAt(pool)),
        ) else {
            return Verdict::Clear;
        };
        let window = millis(window);
        let start = i128::from(self.now.0) - window;
        let in_period = |sampled: UnixMillis| {
            self.history.value(Metric::PoolResetsAt(pool), sampled) == Some(resets_at)
        };
        let points: Vec<(i128, i128)> = self
            .history
            .series(Metric::PoolSpent(pool))
            .iter()
            .filter(|(sampled, _)| i128::from(sampled.0) >= start && in_period(*sampled))
            .map(|(sampled, value)| (i128::from(sampled.0), i128::from(*value)))
            .collect();
        let (Some(&(first_at, first)), Some(&(last_at, last))) = (points.first(), points.last())
        else {
            return Verdict::Unknown;
        };
        let covers_half = (last_at - first_at) * 2 >= window;
        let unbroken = points
            .windows(2)
            .all(|pair| (pair[1].0 - pair[0].0) * 10 <= window);
        let negative = points.iter().any(|(_, value)| *value < 0);
        if !covers_half || !unbroken || negative {
            return Verdict::Unknown;
        }
        let grown = last - first;
        let elapsed = last_at - first_at;
        let remaining = (i128::from(limit) - last).max(0);
        let before_lead = i128::from(resets_at) - millis(lead) - last_at;
        // Products of 64-bit amounts and spans can pass 128 bits; a projection too large for them is unknown.
        let (Some(needed), Some(allowed)) = (
            remaining.checked_mul(elapsed),
            before_lead.checked_mul(grown),
        ) else {
            return Verdict::Unknown;
        };
        let projected = grown > 0 && needed <= allowed;
        let reaches_at = needed
            .checked_add(grown - 1)
            .filter(|_| grown > 0)
            .and_then(|ceiling| last_at.checked_add(ceiling / grown))
            .and_then(|reaches_at| i64::try_from(reaches_at).ok())
            .map(UnixMillis);
        let facts = Facts::Runway {
            spent,
            limit,
            resets_at: UnixMillis(resets_at),
            reaches_at,
        };
        if projected {
            return Verdict::Firing(Firing::new(severity, facts, self.at));
        }
        self.toward_clear(severity, facts)
    }

    // A reading that no longer fires: an open alert counts it toward CLEAR_AFTER and clears at the last of them.
    fn toward_clear(&self, severity: Severity, facts: Facts) -> Verdict {
        let Some(open) = self.open else {
            return Verdict::Clear;
        };
        let clear = open.clear.saturating_add(1);
        if clear >= CLEAR_AFTER {
            return Verdict::Clear;
        }
        Verdict::Firing(Firing {
            severity,
            facts,
            read_at: self.at,
            lower: clear,
            clear,
        })
    }

    fn flag(&self, duration: Duration, severity: Severity, flag: Metric) -> Verdict {
        let Some(latest) = self.read(flag) else {
            return Verdict::Unknown;
        };
        // An open alert clears only after CLEAR_AFTER readings in a row with the flag down; one up again starts over.
        if latest == 0 {
            return self.toward_clear(severity, Facts::Flag);
        }
        let firing = Verdict::Firing(Firing::new(severity, Facts::Flag, self.at));
        if self.open.is_some() {
            return firing;
        }
        let since = self
            .history
            .series(flag)
            .iter()
            .rev()
            .filter(|(sampled, _)| *sampled <= self.at)
            .take_while(|(_, value)| *value != 0)
            .last()
            .map_or(self.at, |(sampled, _)| *sampled);
        if i128::from(self.at.0) - i128::from(since.0) + millis(FLAG_TOLERANCE) >= millis(duration)
        {
            return firing;
        }
        Verdict::Clear
    }

    fn count(&self, window: Duration, reaches: i64, severity: Severity, count: Metric) -> Verdict {
        let start = i128::from(self.now.0) - millis(window);
        let counted: i128 = self
            .history
            .series(count)
            .iter()
            .filter(|(sampled, _)| i128::from(sampled.0) > start && *sampled <= self.now)
            .map(|(_, value)| i128::from(*value))
            .sum();
        if counted < i128::from(reaches) {
            return Verdict::Clear;
        }
        let counted = i64::try_from(counted).unwrap_or(i64::MAX);
        Verdict::Firing(Firing::new(severity, Facts::Count { counted }, self.at))
    }
}

#[cfg(test)]
mod tests {
    use super::{
        AI_READ_EVERY, CLEAR_AFTER, DAY_COUNT_LAG, FLAG_TOLERANCE, Facts, Firing, History, Kind,
        LEVEL_MARGIN, Reads, Rule, RuleId, Rules, SHORTEST_RUNWAY_WINDOW, Severity, Shares, Unfit,
        Verdict,
    };
    use crate::{Event, Metric, Pool, Product, Provider, ReadState, Sample, Source, UnixMillis};
    use std::time::Duration;

    // What one evaluation in a sequence answered, with the counts toward CLEAR_AFTER of a firing.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Seen {
        Firing(Severity, u8, u8),
        Clear,
        Unknown,
    }

    fn at(seconds: i64) -> UnixMillis {
        UnixMillis(1_800_000_000_000 + seconds * 1000)
    }

    fn minutes(count: u64) -> Duration {
        Duration::from_secs(count * 60)
    }

    fn history(source: Source, last_ok: i64, samples: &[(i64, Metric, i64)]) -> History {
        History::new(
            ReadState {
                source,
                last_ok: Some(at(last_ok)),
            },
            samples.iter().map(|(seconds, metric, value)| {
                (
                    at(*seconds),
                    Sample {
                        metric: *metric,
                        value: *value,
                    },
                )
            }),
        )
    }

    fn rule(kind: Kind, subjects: Vec<Metric>) -> Rule {
        Rule::new(RuleId::new("rule").unwrap(), kind, subjects).unwrap()
    }

    // One AI reading of the free day pool at `seconds`, with its limit and reset when the pool is drawn on.
    fn free_day(
        seconds: i64,
        spent: i64,
        held: i64,
        drawn: Option<(i64, i64)>,
    ) -> Vec<(i64, Metric, i64)> {
        let mut samples = vec![
            (seconds, Metric::PoolSpent(Pool::FreeDay), spent),
            (seconds, Metric::PoolHeld(Pool::FreeDay), held),
        ];
        if let Some((limit, resets_at)) = drawn {
            samples.push((seconds, Metric::PoolLimit(Pool::FreeDay), limit));
            samples.push((
                seconds,
                Metric::PoolResetsAt(Pool::FreeDay),
                at(resets_at).0,
            ));
        }
        samples
    }

    fn seen(verdict: Verdict) -> Seen {
        match verdict {
            Verdict::Firing(firing) => Seen::Firing(firing.severity, firing.lower, firing.clear),
            Verdict::Clear => Seen::Clear,
            Verdict::Unknown => Seen::Unknown,
        }
    }

    // Evaluates each history in turn, carrying the firing forward as an open alert keeps it.
    fn carry(
        rule: &Rule,
        subject: Metric,
        steps: &[(i64, History)],
        open: Option<Firing>,
    ) -> Vec<Seen> {
        let mut open = open;
        steps
            .iter()
            .map(|(now, history)| {
                let verdict = rule.evaluate(subject, history, at(*now), open.as_ref());
                open = match verdict {
                    Verdict::Firing(firing) => Some(firing),
                    Verdict::Clear => None,
                    Verdict::Unknown => open,
                };
                seen(verdict)
            })
            .collect()
    }

    #[test]
    fn a_level_fires_at_the_highest_share_spent_plus_held_reaches_as_the_ai_service_judges_it() {
        let level = rule(
            Kind::Level {
                shares: Shares::new(Some(80), Some(95)).unwrap(),
            },
            vec![Metric::PoolSpent(Pool::FreeDay)],
        );
        let reset = 86_400;
        let reading = |spent, held| {
            history(
                Source::Ai,
                0,
                &free_day(0, spent, held, Some((1000, reset))),
            )
        };
        let vectors = [
            ("below the warning share", reading(799, 0), Seen::Clear),
            (
                "at the warning share",
                reading(800, 0),
                Seen::Firing(Severity::Warning, 0, 0),
            ),
            (
                "held counts with spent",
                reading(700, 100),
                Seen::Firing(Severity::Warning, 0, 0),
            ),
            (
                "below the critical share",
                reading(949, 0),
                Seen::Firing(Severity::Warning, 0, 0),
            ),
            (
                "at the critical share",
                reading(900, 50),
                Seen::Firing(Severity::Critical, 0, 0),
            ),
            (
                "past the limit",
                reading(1200, 0),
                Seen::Firing(Severity::Critical, 0, 0),
            ),
            (
                "a pool not drawn on in its period",
                history(Source::Ai, 0, &free_day(0, 0, 0, None)),
                Seen::Clear,
            ),
            (
                "a pool the latest reading left unread",
                history(Source::Ai, 60, &free_day(0, 990, 0, Some((1000, reset)))),
                Seen::Unknown,
            ),
            (
                "a stale source",
                history(
                    Source::Ai,
                    -601,
                    &free_day(-601, 990, 0, Some((1000, reset))),
                ),
                Seen::Unknown,
            ),
        ];

        let judged: Vec<(&str, Seen)> = vectors
            .iter()
            .map(|(name, history, _)| {
                let verdict =
                    level.evaluate(Metric::PoolSpent(Pool::FreeDay), history, at(0), None);
                (*name, seen(verdict))
            })
            .collect();
        let expected: Vec<(&str, Seen)> = vectors
            .iter()
            .map(|(name, _, seen)| (*name, *seen))
            .collect();
        assert_eq!(judged, expected);
        assert_eq!(
            level.evaluate(
                Metric::PoolSpent(Pool::FreeDay),
                &reading(800, 150),
                at(0),
                None
            ),
            Verdict::Firing(Firing::new(
                Severity::Critical,
                Facts::Level {
                    spent: 800,
                    held: 150,
                    limit: 1000,
                    resets_at: at(reset),
                },
                at(0)
            ))
        );
        assert_eq!((CLEAR_AFTER, LEVEL_MARGIN), (3, 5));
    }

    #[test]
    fn a_level_keeps_its_severity_within_the_margin_and_lowers_or_clears_it_only_after_clear_after_readings()
     {
        let both = Shares::new(Some(80), Some(95)).unwrap();
        let reset = 86_400;
        let sequence = |shares: Shares, used: &[i64]| {
            let level = rule(
                Kind::Level { shares },
                vec![Metric::PoolSpent(Pool::FreeDay)],
            );
            let steps: Vec<(i64, History)> = used
                .iter()
                .enumerate()
                .map(|(step, spent)| {
                    let now = 60 * i64::try_from(step).unwrap();
                    (
                        now,
                        history(
                            Source::Ai,
                            now,
                            &free_day(now, *spent, 0, Some((1000, reset))),
                        ),
                    )
                })
                .collect();
            carry(&level, Metric::PoolSpent(Pool::FreeDay), &steps, None)
        };
        let critical = |lower, clear| Seen::Firing(Severity::Critical, lower, clear);
        let warning = |lower, clear| Seen::Firing(Severity::Warning, lower, clear);
        let vectors = [
            (
                "a value hovering at the critical share's edge keeps critical",
                sequence(both, &[950, 949, 901, 950, 949]),
                vec![critical(0, 0); 5],
            ),
            (
                "a value hovering at the warning share's edge keeps warning",
                sequence(both, &[800, 751, 799, 760]),
                vec![warning(0, 0); 4],
            ),
            (
                "a fall from critical to warning after clear_after readings the margin below",
                sequence(both, &[950, 900, 900, 900]),
                vec![
                    critical(0, 0),
                    critical(1, 0),
                    critical(2, 0),
                    warning(0, 0),
                ],
            ),
            (
                "a reading back within the margin starts the count again",
                sequence(both, &[950, 900, 900, 901, 900, 900, 900]),
                vec![
                    critical(0, 0),
                    critical(1, 0),
                    critical(2, 0),
                    critical(0, 0),
                    critical(1, 0),
                    critical(2, 0),
                    warning(0, 0),
                ],
            ),
            (
                "a critical the margin below every share clears without falling to warning",
                sequence(both, &[950, 0, 0, 0]),
                vec![critical(0, 0), critical(1, 1), critical(2, 2), Seen::Clear],
            ),
            (
                "a fall to warning counts on toward the clear",
                sequence(both, &[950, 700, 800, 700, 700, 700]),
                vec![
                    critical(0, 0),
                    critical(1, 1),
                    critical(2, 0),
                    warning(1, 1),
                    warning(2, 2),
                    Seen::Clear,
                ],
            ),
            (
                "a warning clears after clear_after readings the margin below its share",
                sequence(both, &[800, 750, 750, 750]),
                vec![warning(0, 0), warning(1, 1), warning(2, 2), Seen::Clear],
            ),
            (
                "a rise is at once, even counting toward a clear",
                sequence(both, &[800, 750, 960]),
                vec![warning(0, 0), warning(1, 1), critical(0, 0)],
            ),
            (
                "a critical share alone clears straight from critical",
                sequence(Shares::new(None, Some(95)).unwrap(), &[950, 900, 900, 900]),
                vec![critical(0, 0), critical(1, 1), critical(2, 2), Seen::Clear],
            ),
            (
                "a warning share alone holds above its margin",
                sequence(
                    Shares::new(Some(95), None).unwrap(),
                    &[950, 901, 900, 900, 900],
                ),
                vec![
                    warning(0, 0),
                    warning(0, 0),
                    warning(1, 1),
                    warning(2, 2),
                    Seen::Clear,
                ],
            ),
        ];

        let judged: Vec<(&str, Vec<Seen>)> = vectors
            .iter()
            .map(|(name, seen, _)| (*name, seen.clone()))
            .collect();
        let expected: Vec<(&str, Vec<Seen>)> = vectors
            .iter()
            .map(|(name, _, expected)| (*name, expected.clone()))
            .collect();
        assert_eq!(judged, expected);
        let level = rule(
            Kind::Level { shares: both },
            vec![Metric::PoolSpent(Pool::FreeDay)],
        );
        let reading = |seconds, spent| {
            history(
                Source::Ai,
                seconds,
                &free_day(seconds, spent, 0, Some((1000, reset))),
            )
        };
        assert_eq!(
            carry(
                &level,
                Metric::PoolSpent(Pool::FreeDay),
                &[
                    (0, reading(0, 950)),
                    (60, reading(60, 0)),
                    (120, reading(60, 0)),
                    (180, reading(60, 0)),
                    (240, reading(240, 0)),
                    (300, reading(300, 0)),
                ],
                None
            ),
            [
                critical(0, 0),
                critical(1, 1),
                critical(1, 1),
                critical(1, 1),
                critical(2, 2),
                Seen::Clear
            ]
        );
    }

    #[test]
    fn a_level_clears_at_once_when_its_period_resets() {
        let level = rule(
            Kind::Level {
                shares: Shares::new(Some(80), Some(95)).unwrap(),
            },
            vec![Metric::PoolSpent(Pool::FreeDay)],
        );
        let day = 86_400;
        let open = Firing {
            severity: Severity::Warning,
            facts: Facts::Level {
                spent: 900,
                held: 0,
                limit: 1000,
                resets_at: at(day),
            },
            read_at: at(day - 120),
            lower: 1,
            clear: 1,
        };
        let evaluate = |now, samples: Vec<(i64, Metric, i64)>| {
            seen(level.evaluate(
                Metric::PoolSpent(Pool::FreeDay),
                &history(Source::Ai, now, &samples),
                at(now),
                Some(&open),
            ))
        };

        assert_eq!(
            [
                evaluate(day - 60, free_day(day - 60, 900, 0, Some((1000, day)))),
                evaluate(day, free_day(day, 900, 0, Some((1000, 2 * day)))),
                evaluate(day, free_day(day, 0, 0, None)),
                evaluate(day + 60, free_day(day + 60, 10, 0, Some((1000, 2 * day)))),
            ],
            [
                Seen::Firing(Severity::Warning, 0, 0),
                Seen::Clear,
                Seen::Clear,
                Seen::Clear
            ]
        );
    }

    #[test]
    fn a_runway_fires_when_spent_at_its_rate_reaches_the_limit_at_least_its_lead_before_the_period_resets()
     {
        let runway = rule(
            Kind::Runway {
                window: minutes(60),
                lead: minutes(60),
                severity: Severity::Warning,
            },
            vec![Metric::PoolSpent(Pool::FreeDay)],
        );
        let now = 40 * 60;
        // Each minute given, spent grows by 10 from 100 in the period ending at `resets_at` minutes.
        let readings =
            |minutes: &mut dyn Iterator<Item = i64>, resets_at: i64| -> Vec<(i64, Metric, i64)> {
                minutes
                    .flat_map(|minute| {
                        free_day(
                            minute * 60,
                            100 + 10 * minute,
                            7,
                            Some((1000, resets_at * 60)),
                        )
                    })
                    .collect()
            };
        let judge = |samples: Vec<(i64, Metric, i64)>| {
            seen(runway.evaluate(
                Metric::PoolSpent(Pool::FreeDay),
                &history(Source::Ai, now, &samples),
                at(now),
                None,
            ))
        };
        let warning = Seen::Firing(Severity::Warning, 0, 0);
        let vectors = [
            (
                "reaching the limit exactly its lead before the reset",
                judge(readings(&mut (0..=40), 150)),
                warning,
            ),
            (
                "reaching the limit less than its lead before the reset",
                judge(readings(&mut (0..=40), 149)),
                Seen::Clear,
            ),
            (
                "samples covering half the window",
                judge(readings(&mut (10..=40), 150)),
                warning,
            ),
            (
                "samples covering less than half the window",
                judge(readings(&mut (11..=40), 150)),
                Seen::Unknown,
            ),
            (
                "a gap of a tenth of the window",
                judge(readings(&mut (0..=20).chain(26..=40), 150)),
                warning,
            ),
            (
                "a gap a second longer than a tenth of the window",
                judge(
                    (0..=20)
                        .map(|minute| minute * 60 - 1)
                        .chain((26..=40).map(|minute| minute * 60))
                        .flat_map(|seconds| {
                            free_day(seconds, 100 + seconds / 6, 7, Some((1000, 150 * 60)))
                        })
                        .collect(),
                ),
                Seen::Unknown,
            ),
            (
                "too little history",
                judge(readings(&mut (35..=40), 150)),
                Seen::Unknown,
            ),
            (
                "a window across a reset projects from the current period alone",
                judge([readings(&mut (0..=20), 21), readings(&mut (21..=40), 150)].concat()),
                Seen::Unknown,
            ),
            (
                "spent that does not grow",
                judge(
                    (0..=40)
                        .flat_map(|minute| free_day(minute * 60, 500, 0, Some((1000, 150 * 60))))
                        .collect(),
                ),
                Seen::Clear,
            ),
            (
                "a pool already past its limit, its lead before the reset",
                judge(
                    (0..=40)
                        .flat_map(|minute| {
                            free_day(minute * 60, 1000 + minute, 0, Some((1000, 100 * 60)))
                        })
                        .collect(),
                ),
                warning,
            ),
            (
                "a pool not drawn on in its period",
                judge(free_day(now, 0, 0, None)),
                Seen::Clear,
            ),
            (
                "a negative spent",
                judge(
                    [
                        free_day(0, -50, 0, Some((1000, 150 * 60))),
                        readings(&mut (1..=40), 150),
                    ]
                    .concat(),
                ),
                Seen::Unknown,
            ),
            (
                "the shortest window, read every AI_READ_EVERY",
                seen(
                    rule(
                        Kind::Runway {
                            window: SHORTEST_RUNWAY_WINDOW,
                            lead: minutes(1),
                            severity: Severity::Warning,
                        },
                        vec![Metric::PoolSpent(Pool::FreeDay)],
                    )
                    .evaluate(
                        Metric::PoolSpent(Pool::FreeDay),
                        &history(
                            Source::Ai,
                            now,
                            &(30..=40)
                                .flat_map(|minute| {
                                    free_day(
                                        minute * 60,
                                        50 * (minute - 30),
                                        0,
                                        Some((1000, 1440 * 60)),
                                    )
                                })
                                .collect::<Vec<_>>(),
                        ),
                        at(now),
                        None,
                    ),
                ),
                warning,
            ),
            (
                "a lead too long to project in 128 bits",
                seen(
                    rule(
                        Kind::Runway {
                            window: minutes(60),
                            lead: Duration::from_secs(u64::MAX),
                            severity: Severity::Warning,
                        },
                        vec![Metric::PoolSpent(Pool::FreeDay)],
                    )
                    .evaluate(
                        Metric::PoolSpent(Pool::FreeDay),
                        &history(
                            Source::Ai,
                            now,
                            &(0..=40)
                                .flat_map(|minute| {
                                    free_day(
                                        minute * 60,
                                        minute * (i64::MAX / 40),
                                        0,
                                        Some((i64::MAX, 150 * 60)),
                                    )
                                })
                                .collect::<Vec<_>>(),
                        ),
                        at(now),
                        None,
                    ),
                ),
                Seen::Unknown,
            ),
            (
                "samples at the ends of 64 bits",
                seen(
                    runway.evaluate(
                        Metric::PoolSpent(Pool::FreeDay),
                        &History::new(
                            ReadState {
                                source: Source::Ai,
                                last_ok: Some(UnixMillis(i64::MIN + 1 + 5 * 360_000)),
                            },
                            [i64::MIN, i64::MIN / 2, 0, 1, i64::MAX / 2, i64::MAX]
                                .into_iter()
                                .zip(0..)
                                .flat_map(|(spent, step)| {
                                    let sampled = UnixMillis(i64::MIN + 1 + step * 360_000);
                                    [
                                        (Metric::PoolSpent(Pool::FreeDay), spent),
                                        (Metric::PoolLimit(Pool::FreeDay), i64::MAX),
                                        (Metric::PoolResetsAt(Pool::FreeDay), i64::MAX),
                                    ]
                                    .map(|(metric, value)| (sampled, Sample { metric, value }))
                                }),
                        ),
                        UnixMillis(i64::MIN + 1 + 5 * 360_000),
                        None,
                    ),
                ),
                Seen::Unknown,
            ),
            (
                "a stale source",
                seen(runway.evaluate(
                    Metric::PoolSpent(Pool::FreeDay),
                    &history(Source::Ai, -601, &readings(&mut (0..=40), 150)),
                    at(now),
                    None,
                )),
                Seen::Unknown,
            ),
        ];

        let judged: Vec<(&str, Seen)> = vectors
            .iter()
            .map(|(name, seen, _)| (*name, *seen))
            .collect();
        let expected: Vec<(&str, Seen)> = vectors
            .iter()
            .map(|(name, _, expected)| (*name, *expected))
            .collect();
        assert_eq!(judged, expected);
        assert_eq!(
            runway.evaluate(
                Metric::PoolSpent(Pool::FreeDay),
                &history(Source::Ai, now, &readings(&mut (0..=40), 150)),
                at(now),
                None
            ),
            Verdict::Firing(Firing::new(
                Severity::Warning,
                Facts::Runway {
                    spent: 500,
                    limit: 1000,
                    resets_at: at(150 * 60),
                    reaches_at: Some(at(90 * 60)),
                },
                at(now)
            ))
        );
    }

    #[test]
    fn an_open_runway_clears_after_clear_after_readings_without_the_projection_or_at_once_when_its_period_resets()
     {
        let runway = rule(
            Kind::Runway {
                window: minutes(60),
                lead: minutes(60),
                severity: Severity::Warning,
            },
            vec![Metric::PoolSpent(Pool::FreeDay)],
        );
        let open = |resets_at| {
            Firing::new(
                Severity::Warning,
                Facts::Runway {
                    spent: 500,
                    limit: 1000,
                    resets_at: at(resets_at),
                    reaches_at: Some(at(90 * 60)),
                },
                at(39 * 60),
            )
        };
        let steps = |resets_at: i64, last: i64| -> Vec<(i64, History)> {
            (40..=last)
                .map(|now| {
                    let samples: Vec<(i64, Metric, i64)> = (0..=now)
                        .flat_map(|minute| {
                            free_day(minute * 60, 100 + 10 * minute, 0, Some((1000, resets_at)))
                        })
                        .collect();
                    (now * 60, history(Source::Ai, now * 60, &samples))
                })
                .collect()
        };
        let gap: Vec<(i64, Metric, i64)> = (0..=20)
            .chain(30..=40)
            .flat_map(|minute| free_day(minute * 60, 100 + 10 * minute, 0, Some((1000, 149 * 60))))
            .collect();
        let subject = Metric::PoolSpent(Pool::FreeDay);

        assert_eq!(
            carry(&runway, subject, &steps(149 * 60, 42), Some(open(149 * 60))),
            [
                Seen::Firing(Severity::Warning, 1, 1),
                Seen::Firing(Severity::Warning, 2, 2),
                Seen::Clear
            ]
        );
        assert_eq!(
            carry(&runway, subject, &steps(150 * 60, 41), Some(open(150 * 60))),
            [Seen::Firing(Severity::Warning, 0, 0); 2]
        );
        let readings = steps(149 * 60, 42);
        assert_eq!(
            carry(
                &runway,
                subject,
                &[
                    readings[0].clone(),
                    (41 * 60, readings[0].1.clone()),
                    readings[1].clone(),
                    readings[2].clone(),
                ],
                Some(open(149 * 60))
            ),
            [
                Seen::Firing(Severity::Warning, 1, 1),
                Seen::Firing(Severity::Warning, 1, 1),
                Seen::Firing(Severity::Warning, 2, 2),
                Seen::Clear
            ]
        );
        assert_eq!(
            carry(
                &runway,
                subject,
                &[(40 * 60, history(Source::Ai, 40 * 60, &gap))],
                Some(open(149 * 60))
            ),
            [Seen::Unknown]
        );
        assert_eq!(
            carry(
                &runway,
                subject,
                &[(
                    40 * 60,
                    history(
                        Source::Ai,
                        40 * 60,
                        &free_day(40 * 60, 5, 0, Some((1000, 9_000 * 60)))
                    )
                )],
                Some(open(30 * 60))
            ),
            [Seen::Clear]
        );
    }

    #[test]
    fn a_flag_fires_once_up_for_its_duration_less_its_tolerance_and_clears_after_clear_after_readings_down()
     {
        let paused = Metric::FusePaused(Provider::Anthropic);
        let fuse = rule(
            Kind::Flag {
                duration: minutes(1),
                severity: Severity::Critical,
            },
            vec![paused],
        );
        let open = Firing::new(Severity::Critical, Facts::Flag, at(0));
        let down = |clear: u8, read_at: i64| Firing {
            read_at: at(read_at),
            lower: clear,
            clear,
            ..open
        };
        let judge = |last_ok: i64, samples: &[(i64, i64)], open: Option<&Firing>| {
            let samples: Vec<(i64, Metric, i64)> = samples
                .iter()
                .map(|(seconds, value)| (*seconds, paused, *value))
                .collect();
            seen(fuse.evaluate(
                paused,
                &history(Source::Ai, last_ok, &samples),
                at(last_ok),
                open,
            ))
        };
        let critical = Seen::Firing(Severity::Critical, 0, 0);
        let vectors = [
            (
                "up for its duration",
                judge(120, &[(0, 0), (60, 1), (120, 1)], None),
                critical,
            ),
            (
                "up for its duration less its tolerance",
                judge(90, &[(0, 0), (60, 1), (90, 1)], None),
                critical,
            ),
            (
                "up for a second less than that",
                judge(89, &[(0, 0), (60, 1), (89, 1)], None),
                Seen::Clear,
            ),
            (
                "up at one reading alone",
                judge(60, &[(0, 0), (60, 1)], None),
                Seen::Clear,
            ),
            (
                "down",
                judge(120, &[(0, 1), (60, 1), (120, 0)], None),
                Seen::Clear,
            ),
            (
                "up across a gap in its samples",
                judge(300, &[(0, 1), (300, 1)], None),
                critical,
            ),
            (
                "up again after a fall",
                judge(120, &[(0, 1), (60, 0), (120, 1)], None),
                Seen::Clear,
            ),
            (
                "an open alert while it is up",
                judge(120, &[(120, 1)], Some(&open)),
                critical,
            ),
            (
                "an open alert at its first reading down",
                judge(120, &[(60, 1), (120, 0)], Some(&open)),
                Seen::Firing(Severity::Critical, 1, 1),
            ),
            (
                "an open alert at its CLEAR_AFTER-th reading down in a row",
                judge(180, &[(120, 0), (180, 0)], Some(&down(2, 120))),
                Seen::Clear,
            ),
            (
                "an open alert up again after readings down",
                judge(180, &[(120, 0), (180, 1)], Some(&down(2, 120))),
                critical,
            ),
            (
                "the reading an open alert last judged, judged again",
                judge(120, &[(60, 0), (120, 0)], Some(&down(2, 120))),
                Seen::Firing(Severity::Critical, 2, 2),
            ),
            (
                "a reading without the flag",
                judge(120, &[(0, 1), (60, 1)], Some(&open)),
                Seen::Unknown,
            ),
            (
                "a stale source",
                seen(fuse.evaluate(
                    paused,
                    &history(Source::Ai, 0, &[(0, paused, 1)]),
                    at(601),
                    Some(&open),
                )),
                Seen::Unknown,
            ),
        ];

        let judged: Vec<(&str, Seen)> = vectors
            .iter()
            .map(|(name, seen, _)| (*name, *seen))
            .collect();
        let expected: Vec<(&str, Seen)> = vectors
            .iter()
            .map(|(name, _, expected)| (*name, *expected))
            .collect();
        assert_eq!(judged, expected);
        assert_eq!(FLAG_TOLERANCE * 2, AI_READ_EVERY);
    }

    #[test]
    fn a_count_fires_while_its_window_holds_its_number_whether_counted_by_closed_day_or_by_step() {
        let refunded = Metric::OnePeriodsRefunded;
        let logged = Metric::EventsCounted(Event::GymSetLogged);
        let count = |metric, reaches| {
            rule(
                Kind::Count {
                    window: minutes(24 * 60),
                    reaches,
                    severity: Severity::Warning,
                },
                vec![metric],
            )
        };
        let day = 86_400;
        let judge_of = |metric, reaches, now: i64, samples: &[(i64, i64)]| {
            let samples: Vec<(i64, Metric, i64)> = samples
                .iter()
                .map(|(seconds, value)| (*seconds, metric, *value))
                .collect();
            count(metric, reaches).evaluate(
                metric,
                &history(Source::Backend, now, &samples),
                at(now),
                None,
            )
        };
        let judge =
            |reaches, now, samples: &[(i64, i64)]| judge_of(refunded, reaches, now, samples);
        let steps = |reaches, now, samples: &[(i64, i64)]| judge_of(logged, reaches, now, samples);
        let counted = |counted, now| {
            Verdict::Firing(Firing::new(
                Severity::Warning,
                Facts::Count { counted },
                at(now),
            ))
        };
        let vectors = [
            (
                "a day's count before its day closed",
                judge(1, -1, &[(0, 1)]),
                Verdict::Clear,
            ),
            (
                "a day's count at the instant its day closed",
                judge(1, 0, &[(0, 1)]),
                counted(1, 0),
            ),
            (
                "a day's count until a day after its day closed",
                judge(1, day - 1, &[(0, 1)]),
                counted(1, day - 1),
            ),
            (
                "a day's count a day after its day closed",
                judge(1, day, &[(0, 1)]),
                Verdict::Clear,
            ),
            (
                "next day's count of none",
                judge(1, day, &[(0, 1), (day, 0)]),
                Verdict::Clear,
            ),
            (
                "a day with nothing counted",
                judge(1, 60, &[(0, 0)]),
                Verdict::Clear,
            ),
            (
                "missed days counted by one reading, each at its own close",
                judge(
                    1,
                    35 * day + 600,
                    &(1..=35)
                        .map(|closed| (closed * day, i64::from(closed < 35) * 5))
                        .collect::<Vec<_>>(),
                ),
                Verdict::Clear,
            ),
            (
                "missed days counted by one reading, the last with a refund",
                judge(
                    1,
                    35 * day + 600,
                    &(1..=35).map(|closed| (closed * day, 1)).collect::<Vec<_>>(),
                ),
                counted(1, 35 * day + 600),
            ),
            (
                "steps reaching the number",
                steps(
                    3,
                    day,
                    &[
                        (day - 72_000, 1),
                        (day - 36_000, 0),
                        (day - 900, 1),
                        (day, 1),
                    ],
                ),
                counted(3, day),
            ),
            (
                "steps short of the number",
                steps(3, day, &[(day - 36_000, 1), (day, 1)]),
                Verdict::Clear,
            ),
            (
                "steps whose oldest left the window",
                steps(3, day, &[(0, 1), (day - 36_000, 1), (day, 1)]),
                Verdict::Clear,
            ),
            (
                "an open count whose window passed after its last reading",
                rule(
                    Kind::Count {
                        window: minutes(30),
                        reaches: 1,
                        severity: Severity::Warning,
                    },
                    vec![logged],
                )
                .evaluate(
                    logged,
                    &history(Source::Backend, 0, &[(0, logged, 1)]),
                    at(31 * 60),
                    Some(&Firing::new(
                        Severity::Warning,
                        Facts::Count { counted: 1 },
                        at(0),
                    )),
                ),
                Verdict::Clear,
            ),
            (
                "a stale source",
                count(refunded, 1).evaluate(
                    refunded,
                    &history(Source::Backend, 0, &[(0, refunded, 5)]),
                    at(3_601),
                    None,
                ),
                Verdict::Unknown,
            ),
        ];

        let judged: Vec<(&str, Verdict)> = vectors
            .iter()
            .map(|(name, verdict, _)| (*name, *verdict))
            .collect();
        let expected: Vec<(&str, Verdict)> = vectors
            .iter()
            .map(|(name, _, expected)| (*name, *expected))
            .collect();
        assert_eq!(judged, expected);
    }

    #[test]
    fn a_rule_watches_only_subjects_of_one_metric_that_its_kind_fits() {
        let level = Kind::Level {
            shares: Shares::new(Some(80), None).unwrap(),
        };
        let runway = Kind::Runway {
            window: minutes(60),
            lead: minutes(60),
            severity: Severity::Warning,
        };
        let flag = Kind::Flag {
            duration: minutes(1),
            severity: Severity::Critical,
        };
        let count = Kind::Count {
            window: minutes(24 * 60),
            reaches: 1,
            severity: Severity::Warning,
        };
        let fits = |kind, subjects: &[Metric]| {
            Rule::new(RuleId::new("rule").unwrap(), kind, subjects.to_vec())
                .map(|rule| rule.source())
        };
        let runway_over = |window| Kind::Runway {
            window,
            lead: minutes(1),
            severity: Severity::Warning,
        };
        let year_and_more = Duration::from_secs(400 * 86_400);
        let each_provider = Provider::ALL.map(Metric::FusePaused);

        assert_eq!(
            [
                fits(level, &[Metric::PoolSpent(Pool::FreeMonth)]),
                fits(level, &[Metric::PoolHeld(Pool::FreeMonth)]),
                fits(level, &[Metric::PoolLimit(Pool::FreeMonth)]),
                fits(level, &[Metric::FuseSpent(Provider::OpenAi)]),
                fits(runway, &[Metric::PoolSpent(Pool::BackgroundMonth)]),
                fits(runway, &[Metric::BackgroundHourUsed]),
                fits(flag, &each_provider),
                fits(flag, &[Metric::PoolSpent(Pool::FreeDay)]),
                fits(flag, &[Metric::OnePaying]),
                fits(count, &[Metric::OnePeriodsRefunded]),
                fits(count, &[Metric::AccountsActive(Product::Gym)]),
                fits(count, &[Metric::OnePaying]),
                fits(count, &[Metric::FusePaused(Provider::OpenAi)]),
                fits(count, &[Metric::PoolResetsAt(Pool::FreeDay)]),
                fits(flag, &[]),
                fits(
                    flag,
                    &[
                        Metric::FusePaused(Provider::Anthropic),
                        Metric::FuseSpent(Provider::OpenAi)
                    ]
                ),
                fits(
                    count,
                    &[Metric::OnePeriodsRefunded, Metric::OnePeriodsStarted]
                ),
                fits(
                    runway_over(SHORTEST_RUNWAY_WINDOW),
                    &[Metric::PoolSpent(Pool::FreeDay)]
                ),
                fits(
                    runway_over(SHORTEST_RUNWAY_WINDOW - Duration::from_millis(1)),
                    &[Metric::PoolSpent(Pool::FreeDay)]
                ),
                fits(
                    runway_over(year_and_more),
                    &[Metric::PoolSpent(Pool::FreeDay)]
                ),
                fits(
                    runway_over(Duration::from_secs(60)),
                    &[Metric::FusePaused(Provider::OpenAi)]
                ),
            ],
            [
                Ok(Source::Ai),
                Err(Unfit::Metric),
                Err(Unfit::Metric),
                Err(Unfit::Metric),
                Ok(Source::Ai),
                Err(Unfit::Metric),
                Ok(Source::Ai),
                Err(Unfit::Metric),
                Err(Unfit::Metric),
                Ok(Source::Backend),
                Ok(Source::Backend),
                Err(Unfit::Metric),
                Err(Unfit::Metric),
                Err(Unfit::Metric),
                Err(Unfit::Metric),
                Err(Unfit::Metric),
                Err(Unfit::Metric),
                Ok(Source::Ai),
                Err(Unfit::RunwayWindow),
                Ok(Source::Ai),
                Err(Unfit::Metric),
            ]
        );
        assert_eq!(
            (AI_READ_EVERY, SHORTEST_RUNWAY_WINDOW),
            (Duration::from_secs(60), Duration::from_secs(600))
        );
    }

    #[test]
    fn a_count_of_a_metric_counted_by_closed_day_takes_only_a_window_longer_than_the_day_count_lag()
    {
        let count_over = |window, metric| {
            Rule::new(
                RuleId::new("rule").unwrap(),
                Kind::Count {
                    window,
                    reaches: 1,
                    severity: Severity::Warning,
                },
                vec![metric],
            )
            .map(|rule| rule.source())
        };
        let by_day: Vec<Metric> = Metric::every()
            .into_iter()
            .filter(|metric| metric.counts_a_day())
            .collect();
        let longer = DAY_COUNT_LAG + Duration::from_millis(1);
        let logged = Metric::EventsCounted(Event::GymSetLogged);

        assert_eq!(
            by_day
                .iter()
                .map(|metric| (
                    metric.key(),
                    metric.subject(),
                    count_over(DAY_COUNT_LAG, *metric),
                    count_over(longer, *metric)
                ))
                .collect::<Vec<_>>(),
            [
                ("accounts.created", None),
                ("accounts.active", Some("roadmap")),
                ("accounts.active", Some("journal")),
                ("accounts.active", Some("gym")),
                ("one.periods_started", None),
                ("one.periods_refunded", None),
                ("feedback.kept", Some("roadmap-report")),
                ("feedback.kept", Some("coach-answer")),
                ("feedback.kept", Some("other")),
            ]
            .map(|(key, subject)| (
                key,
                subject,
                Err(Unfit::DayCountWindow),
                Ok(Source::Backend)
            ))
        );
        assert_eq!(
            [
                count_over(Duration::from_millis(1), logged),
                count_over(DAY_COUNT_LAG, logged),
                count_over(Duration::from_millis(1), Metric::OnePaying),
                count_over(Duration::from_secs(86_400), Metric::OnePeriodsRefunded),
            ],
            [
                Ok(Source::Backend),
                Ok(Source::Backend),
                Err(Unfit::Metric),
                Ok(Source::Backend),
            ]
        );
        assert_eq!(DAY_COUNT_LAG, Duration::from_secs(6 * 3_600 + 15 * 60));
    }

    #[test]
    fn the_rules_files_numbers_ids_and_severities_are_refused_outside_their_closed_sets() {
        let share = |warning, critical| Shares::new(warning, critical).is_some();
        assert_eq!(
            [
                share(Some(80), Some(95)),
                share(None, Some(95)),
                share(Some(95), None),
                share(Some(6), Some(100)),
                share(None, None),
                share(Some(95), Some(80)),
                share(Some(95), Some(95)),
                share(Some(5), None),
                share(None, Some(101)),
                share(Some(0), Some(50)),
            ],
            [
                true, true, true, true, false, false, false, false, false, false
            ]
        );
        assert_eq!(
            ["ai.free_day.level", "one.refund", "a", "x_1.y"]
                .map(|id| RuleId::new(id).map(|id| id.as_str().to_owned())),
            ["ai.free_day.level", "one.refund", "a", "x_1.y"].map(|id| Some(id.to_owned()))
        );
        assert_eq!(
            [
                "",
                "Ai.level",
                "ai level",
                "ai-level",
                "ai/level",
                "é",
                &"a".repeat(65)
            ]
            .map(|id| RuleId::new(id).is_some()),
            [false; 7]
        );
        assert!(RuleId::new(&"a".repeat(64)).is_some());
        assert_eq!(
            ["warning", "critical", "Warning", "info", ""].map(Severity::parse),
            [
                Some(Severity::Warning),
                Some(Severity::Critical),
                None,
                None,
                None
            ]
        );
        assert!(Severity::Warning < Severity::Critical);
    }

    #[test]
    fn ids_are_unique_and_the_first_repeated_one_is_named_by_its_position() {
        let rule = |id: &str| {
            Rule::new(
                RuleId::new(id).unwrap(),
                Kind::Flag {
                    duration: minutes(1),
                    severity: Severity::Critical,
                },
                vec![Metric::FusePaused(Provider::OpenAi)],
            )
            .unwrap()
        };

        assert_eq!(
            Rules::new(vec![rule("a"), rule("b"), rule("a"), rule("b")]),
            Err(2)
        );
        assert_eq!(Rules::new(vec![]).map(|rules| rules.all().len()), Ok(0));
        assert_eq!(
            Rules::new(vec![rule("a"), rule("b")]).map(|rules| rules
                .all()
                .iter()
                .map(|rule| rule.id().as_str().to_owned())
                .collect::<Vec<_>>()),
            Ok(vec!["a".to_owned(), "b".to_owned()])
        );
    }

    #[test]
    fn each_kind_reads_back_far_enough_to_judge_its_subject() {
        let now = at(0);
        let reads = |kind, subject| rule(kind, vec![subject]).reads(subject, now);
        let since = |seconds: i64| at(-seconds);

        assert_eq!(
            [
                reads(
                    Kind::Level {
                        shares: Shares::new(Some(80), Some(95)).unwrap()
                    },
                    Metric::PoolSpent(Pool::FreeDay)
                ),
                reads(
                    Kind::Runway {
                        window: minutes(24 * 60),
                        lead: minutes(24 * 60),
                        severity: Severity::Warning
                    },
                    Metric::PoolSpent(Pool::FreeMonth)
                ),
                reads(
                    Kind::Runway {
                        window: minutes(10),
                        lead: minutes(5),
                        severity: Severity::Warning
                    },
                    Metric::PoolSpent(Pool::FreeMonth)
                ),
                reads(
                    Kind::Flag {
                        duration: minutes(1),
                        severity: Severity::Critical
                    },
                    Metric::FusePaused(Provider::Anthropic)
                ),
                reads(
                    Kind::Count {
                        window: minutes(24 * 60),
                        reaches: 1,
                        severity: Severity::Warning
                    },
                    Metric::OnePeriodsRefunded
                ),
            ],
            [
                Reads {
                    metrics: vec![
                        Metric::PoolSpent(Pool::FreeDay),
                        Metric::PoolHeld(Pool::FreeDay),
                        Metric::PoolLimit(Pool::FreeDay),
                        Metric::PoolResetsAt(Pool::FreeDay),
                    ],
                    since: since(600),
                },
                Reads {
                    metrics: vec![
                        Metric::PoolSpent(Pool::FreeMonth),
                        Metric::PoolLimit(Pool::FreeMonth),
                        Metric::PoolResetsAt(Pool::FreeMonth),
                    ],
                    since: since(86_400),
                },
                Reads {
                    metrics: vec![
                        Metric::PoolSpent(Pool::FreeMonth),
                        Metric::PoolLimit(Pool::FreeMonth),
                        Metric::PoolResetsAt(Pool::FreeMonth),
                    ],
                    since: since(600),
                },
                Reads {
                    metrics: vec![Metric::FusePaused(Provider::Anthropic)],
                    since: since(660),
                },
                Reads {
                    metrics: vec![Metric::OnePeriodsRefunded],
                    since: since(86_400),
                },
            ]
        );
    }

    #[test]
    fn the_rules_of_a_source_read_each_metric_any_of_them_reads_from_the_earliest_lookback() {
        let now = at(0);
        let rules = Rules::new(vec![
            Rule::new(
                RuleId::new("level").unwrap(),
                Kind::Level {
                    shares: Shares::new(Some(80), Some(95)).unwrap(),
                },
                vec![Metric::PoolSpent(Pool::FreeDay)],
            )
            .unwrap(),
            Rule::new(
                RuleId::new("runway").unwrap(),
                Kind::Runway {
                    window: minutes(60),
                    lead: minutes(60),
                    severity: Severity::Warning,
                },
                vec![Metric::PoolSpent(Pool::FreeDay)],
            )
            .unwrap(),
            Rule::new(
                RuleId::new("refund").unwrap(),
                Kind::Count {
                    window: minutes(24 * 60),
                    reaches: 1,
                    severity: Severity::Warning,
                },
                vec![Metric::OnePeriodsRefunded],
            )
            .unwrap(),
        ])
        .unwrap();

        assert_eq!(
            [
                rules.reads(Source::Ai, now),
                rules.reads(Source::Backend, now),
                Rules::default().reads(Source::Ai, now),
            ],
            [
                Reads {
                    metrics: vec![
                        Metric::PoolSpent(Pool::FreeDay),
                        Metric::PoolHeld(Pool::FreeDay),
                        Metric::PoolLimit(Pool::FreeDay),
                        Metric::PoolResetsAt(Pool::FreeDay),
                    ],
                    since: at(-3_600),
                },
                Reads {
                    metrics: vec![Metric::OnePeriodsRefunded],
                    since: at(-86_400),
                },
                Reads {
                    metrics: vec![],
                    since: now,
                },
            ]
        );
        assert_eq!(
            rules
                .of(Source::Ai)
                .map(|rule| rule.id().as_str())
                .collect::<Vec<_>>(),
            ["level", "runway"]
        );
    }
}

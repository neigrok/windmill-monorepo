use crate::NanoUsd;
use std::fmt;
use std::time::Duration;

// A system the service reads (spec D-1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    Ai,
    Backend,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ai => "ai",
            Self::Backend => "backend",
        }
    }

    // STALE_AFTER (spec §13).
    pub fn stale_after(self) -> Duration {
        match self {
            Self::Ai => Duration::from_secs(10 * 60),
            Self::Backend => Duration::from_secs(60 * 60),
        }
    }
}

// An instant in milliseconds since the Unix epoch, as the sources write their periods.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UnixMillis(pub i64);

// What a metric's value counts (spec D-3); every value is a 64-bit integer (D-4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Unit {
    NanoUsd,
    Count,
    Flag,
    Ms,
}

impl Unit {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NanoUsd => "nano_usd",
            Self::Count => "count",
            Self::Flag => "flag",
            Self::Ms => "ms",
        }
    }
}

// The AI service's shared budgets (spec §3.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Pool {
    FreeDay,
    FreeMonth,
    BackgroundDay,
    BackgroundMonth,
}

impl Pool {
    pub const ALL: [Self; 4] = [
        Self::FreeDay,
        Self::FreeMonth,
        Self::BackgroundDay,
        Self::BackgroundMonth,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::FreeDay => "free_day",
            Self::FreeMonth => "free_month",
            Self::BackgroundDay => "background_day",
            Self::BackgroundMonth => "background_month",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|pool| pool.as_str() == name)
    }
}

// The providers whose hourly fuse the AI service keeps (spec §3.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Provider {
    Anthropic,
    OpenAi,
}

impl Provider {
    pub const ALL: [Self; 2] = [Self::Anthropic, Self::OpenAi];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Anthropic => "anthropic",
            Self::OpenAi => "openai",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|provider| provider.as_str() == name)
    }
}

// The products an account is counted active in (spec §4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Product {
    Roadmap,
    Journal,
    Gym,
}

impl Product {
    pub const ALL: [Self; 3] = [Self::Roadmap, Self::Journal, Self::Gym];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Roadmap => "roadmap",
            Self::Journal => "journal",
            Self::Gym => "gym",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|product| product.as_str() == name)
    }
}

// A named quantity together with its subject (spec §4), so a metric cannot be named with a subject it does not have.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Metric {
    PoolSpent(Pool),
    PoolHeld(Pool),
    PoolLimit(Pool),
    PoolResetsAt(Pool),
    FusePaused(Provider),
    FuseSpent(Provider),
    BackgroundHourUsed,
    AccountsCreated,
    AccountsActive(Product),
    OnePaying,
    OnePeriodsStarted,
    OnePeriodsRefunded,
}

impl Metric {
    // Every metric with each of its subjects, in the order spec §4 lists them. A variant added to the enum is added here.
    pub fn every() -> Vec<Self> {
        let mut metrics = Vec::new();
        for pool in Pool::ALL {
            metrics.extend([
                Self::PoolSpent(pool),
                Self::PoolHeld(pool),
                Self::PoolLimit(pool),
                Self::PoolResetsAt(pool),
            ]);
        }
        for provider in Provider::ALL {
            metrics.extend([Self::FusePaused(provider), Self::FuseSpent(provider)]);
        }
        metrics.extend([Self::BackgroundHourUsed, Self::AccountsCreated]);
        metrics.extend(Product::ALL.map(Self::AccountsActive));
        metrics.extend([
            Self::OnePaying,
            Self::OnePeriodsStarted,
            Self::OnePeriodsRefunded,
        ]);
        metrics
    }

    // The metric a key and a subject name, as the rules file writes them; none when no metric has both (spec §5.1).
    pub fn parse(key: &str, subject: Option<&str>) -> Option<Self> {
        Self::every()
            .into_iter()
            .find(|metric| metric.key() == key && metric.subject() == subject)
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::PoolSpent(_) => "ai.pool.spent",
            Self::PoolHeld(_) => "ai.pool.held",
            Self::PoolLimit(_) => "ai.pool.limit",
            Self::PoolResetsAt(_) => "ai.pool.resets_at",
            Self::FusePaused(_) => "ai.fuse.paused",
            Self::FuseSpent(_) => "ai.fuse.spent",
            Self::BackgroundHourUsed => "ai.background_hour.used",
            Self::AccountsCreated => "accounts.created",
            Self::AccountsActive(_) => "accounts.active",
            Self::OnePaying => "one.paying",
            Self::OnePeriodsStarted => "one.periods_started",
            Self::OnePeriodsRefunded => "one.periods_refunded",
        }
    }

    pub fn subject(self) -> Option<&'static str> {
        match self {
            Self::PoolSpent(pool)
            | Self::PoolHeld(pool)
            | Self::PoolLimit(pool)
            | Self::PoolResetsAt(pool) => Some(pool.as_str()),
            Self::FusePaused(provider) | Self::FuseSpent(provider) => Some(provider.as_str()),
            Self::AccountsActive(product) => Some(product.as_str()),
            Self::BackgroundHourUsed
            | Self::AccountsCreated
            | Self::OnePaying
            | Self::OnePeriodsStarted
            | Self::OnePeriodsRefunded => None,
        }
    }

    pub fn unit(self) -> Unit {
        match self {
            Self::PoolSpent(_)
            | Self::PoolHeld(_)
            | Self::PoolLimit(_)
            | Self::FuseSpent(_)
            | Self::BackgroundHourUsed => Unit::NanoUsd,
            Self::PoolResetsAt(_) => Unit::Ms,
            Self::FusePaused(_) => Unit::Flag,
            Self::AccountsCreated
            | Self::AccountsActive(_)
            | Self::OnePaying
            | Self::OnePeriodsStarted
            | Self::OnePeriodsRefunded => Unit::Count,
        }
    }
}

// One value of one metric (spec D-4), at the instant of the reading that produced it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sample {
    pub metric: Metric,
    pub value: i64,
}

impl Sample {
    pub fn money(metric: Metric, amount: NanoUsd) -> Self {
        Self {
            metric,
            value: amount.nanos(),
        }
    }

    pub fn flag(metric: Metric, raised: bool) -> Self {
        Self {
            metric,
            value: i64::from(raised),
        }
    }

    pub fn instant(metric: Metric, at: UnixMillis) -> Self {
        Self {
            metric,
            value: at.0,
        }
    }
}

// Why a reading failed, or, for `AmbiguousBudget`, why it left a pool unread, from a closed set: never a URL, a secret
// or what the source answered (spec §11).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Cause {
    Timeout,
    Connect,
    Status(u16),
    Decode,
    AmbiguousBudget,
}

impl fmt::Display for Cause {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Timeout => formatter.write_str("timeout"),
            Self::Connect => formatter.write_str("connect"),
            Self::Status(code) => write!(formatter, "status_{code}"),
            Self::Decode => formatter.write_str("decode"),
            Self::AmbiguousBudget => formatter.write_str("ambiguous_budget"),
        }
    }
}

// One read of one source at one instant: what the source answered, or the cause it failed (spec D-2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reading {
    pub source: Source,
    pub at: UnixMillis,
    pub outcome: Result<Answer, Cause>,
}

// What a source answered: its samples, and the pools it left unread because two of their budgets hold the instant
// (spec §3.1), which keep no sample from this reading. A reading with such a pool is partial; the source still answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    pub samples: Vec<Sample>,
    pub ambiguous: Vec<Pool>,
}

// What the service knows of a source's readings: when one last succeeded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReadState {
    pub source: Source,
    pub last_ok: Option<UnixMillis>,
}

impl ReadState {
    // Stale once no reading has succeeded for longer than the source's STALE_AFTER; one never read is stale (§5.2).
    pub fn stale(&self, now: UnixMillis) -> bool {
        let bound = i64::try_from(self.source.stale_after().as_millis()).unwrap_or(i64::MAX);
        self.last_ok
            .is_none_or(|last_ok| now.0.saturating_sub(last_ok.0) > bound)
    }
}

#[cfg(test)]
mod tests {
    use super::{Metric, Pool, Product, Provider, ReadState, Source, UnixMillis};

    #[test]
    fn each_metric_names_its_key_subject_and_unit_as_the_spec_lists_them() {
        let named: Vec<(&str, Option<&str>, &str)> = Metric::every()
            .iter()
            .map(|metric| (metric.key(), metric.subject(), metric.unit().as_str()))
            .collect();

        let pool = |subject| {
            [
                ("ai.pool.spent", Some(subject), "nano_usd"),
                ("ai.pool.held", Some(subject), "nano_usd"),
                ("ai.pool.limit", Some(subject), "nano_usd"),
                ("ai.pool.resets_at", Some(subject), "ms"),
            ]
        };
        let fuse = |subject| {
            [
                ("ai.fuse.paused", Some(subject), "flag"),
                ("ai.fuse.spent", Some(subject), "nano_usd"),
            ]
        };
        let expected: Vec<(&str, Option<&str>, &str)> = [
            pool("free_day").as_slice(),
            &pool("free_month"),
            &pool("background_day"),
            &pool("background_month"),
            &fuse("anthropic"),
            &fuse("openai"),
            &[("ai.background_hour.used", None, "nano_usd")],
            &[("accounts.created", None, "count")],
            &[
                ("accounts.active", Some("roadmap"), "count"),
                ("accounts.active", Some("journal"), "count"),
                ("accounts.active", Some("gym"), "count"),
            ],
            &[
                ("one.paying", None, "count"),
                ("one.periods_started", None, "count"),
                ("one.periods_refunded", None, "count"),
            ],
        ]
        .concat();
        assert_eq!(named, expected);
        assert_eq!(
            Product::ALL.map(|product| Product::parse(product.as_str())),
            Product::ALL.map(Some)
        );
        assert_eq!(["Gym", "gym ", "coach", ""].map(Product::parse), [None; 4]);
        assert_eq!(
            Pool::ALL.map(|pool| Pool::parse(pool.as_str())),
            Pool::ALL.map(Some)
        );
        assert_eq!(
            Provider::ALL.map(|provider| Provider::parse(provider.as_str())),
            Provider::ALL.map(Some)
        );
        assert_eq!(
            ["installation", "grant", "Free_day", "free_day ", "open_ai"].map(Pool::parse),
            [None; 5]
        );
        assert_eq!(Provider::parse("OpenAI"), None);
    }

    #[test]
    fn a_metric_is_parsed_only_from_its_own_key_with_a_subject_it_has() {
        let every = Metric::every();
        assert_eq!(
            every
                .iter()
                .map(|metric| Metric::parse(metric.key(), metric.subject()))
                .collect::<Vec<_>>(),
            every.iter().copied().map(Some).collect::<Vec<_>>()
        );
        assert_eq!(
            [
                Metric::parse("ai.pool.spent", None),
                Metric::parse("ai.pool.spent", Some("anthropic")),
                Metric::parse("ai.fuse.paused", Some("free_day")),
                Metric::parse("ai.background_hour.used", Some("free_day")),
                Metric::parse("accounts.active", None),
                Metric::parse("accounts.active", Some("coach")),
                Metric::parse("one.paying", Some("gym")),
                Metric::parse("one.refund", None),
                Metric::parse("", None),
            ],
            [None; 9]
        );
        assert_eq!(
            Metric::parse("one.periods_refunded", None),
            Some(Metric::OnePeriodsRefunded)
        );
    }

    #[test]
    fn the_backend_source_turns_stale_once_an_hour_passes_without_a_reading_that_succeeded() {
        let read_at = UnixMillis(1_800_000_000_000);
        let state = ReadState {
            source: Source::Backend,
            last_ok: Some(read_at),
        };
        assert_eq!(Source::Backend.as_str(), "backend");
        assert_eq!(
            [3_600_000, 3_600_001].map(|millis| state.stale(UnixMillis(read_at.0 + millis))),
            [false, true]
        );
    }

    #[test]
    fn the_ai_source_turns_stale_once_ten_minutes_pass_without_a_reading_that_succeeded() {
        let read_at = UnixMillis(1_800_000_000_000);
        let state = ReadState {
            source: Source::Ai,
            last_ok: Some(read_at),
        };
        let never = ReadState {
            source: Source::Ai,
            last_ok: None,
        };
        let after = |millis: i64| UnixMillis(read_at.0 + millis);

        assert_eq!(
            [
                state.stale(read_at),
                state.stale(after(599_999)),
                state.stale(after(600_000)),
                state.stale(after(600_001)),
                state.stale(after(-60_000)),
                never.stale(read_at),
            ],
            [false, false, false, true, false, true]
        );
    }
}

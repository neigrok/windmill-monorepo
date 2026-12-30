use crate::{CountedDay, EventStep, NanoUsd};
use std::fmt;
use std::time::Duration;

// A system the service reads (spec D-1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    Ai,
    Backend,
}

impl Source {
    pub const ALL: [Self; 2] = [Self::Ai, Self::Backend];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ai => "ai",
            Self::Backend => "backend",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|source| source.as_str() == name)
    }

    // STALE_AFTER (spec §13).
    pub fn stale_after(self) -> Duration {
        match self {
            Self::Ai => Duration::from_secs(10 * 60),
            Self::Backend => Duration::from_secs(60 * 60),
        }
    }
}

// SAMPLE_RETENTION (spec §13): how long raw samples are kept; a day's daily row is kept for as long as the service runs.
pub const SAMPLE_RETENTION: Duration = Duration::from_secs(35 * 24 * 60 * 60);
// How long after a UTC day ends its daily row is made, past any reading still committing as it ended.
pub const DAILY_SETTLE: Duration = Duration::from_secs(60 * 60);
const UTC_DAY_MS: i64 = 24 * 60 * 60 * 1000;

// An instant in milliseconds since the Unix epoch, as the sources write their periods.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UnixMillis(pub i64);

// A day counted from the Unix epoch, shown as its proleptic Gregorian date, `2026-12-09`: the UTC day of an instant, or a
// day in the owner's time zone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CivilDate(pub i64);

impl fmt::Display for CivilDate {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Days to a civil date, after Howard Hinnant's days_from_civil inverse: eras of 400 years from 0000-03-01.
        let shifted = i128::from(self.0) + 719_468;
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

// The event names the backend source counts (spec §3.2), from the closed sets the clients send to `POST /v1/events`, each
// with the product whose use it shows: an account is active in a product on a day it records one of that product's.
// Every name is a change a person made to their own roadmap, journal or training log, or a question they put to its
// Coach; opening a screen, onboarding and the app's own lifecycle are left out, as are the server's own events.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Event {
    Birth,
    RoadmapBoardComplete,
    RoadmapBoardEdit,
    RoadmapCoachTurn,
    JournalLineSaved,
    JournalTalkStarted,
    GymSessionStarted,
    GymSetLogged,
    GymSessionFinished,
    GymRoutineSaved,
    GymBodyweightSaved,
    GymAskStarted,
}

impl Event {
    pub const ALL: [Self; 12] = [
        Self::Birth,
        Self::RoadmapBoardComplete,
        Self::RoadmapBoardEdit,
        Self::RoadmapCoachTurn,
        Self::JournalLineSaved,
        Self::JournalTalkStarted,
        Self::GymSessionStarted,
        Self::GymSetLogged,
        Self::GymSessionFinished,
        Self::GymRoutineSaved,
        Self::GymBodyweightSaved,
        Self::GymAskStarted,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Birth => "birth",
            Self::RoadmapBoardComplete => "roadmap_board_complete",
            Self::RoadmapBoardEdit => "roadmap_board_edit",
            Self::RoadmapCoachTurn => "roadmap_coach_turn",
            Self::JournalLineSaved => "journal_line_saved",
            Self::JournalTalkStarted => "journal_talk_started",
            Self::GymSessionStarted => "gym_session_started",
            Self::GymSetLogged => "gym_set_logged",
            Self::GymSessionFinished => "gym_session_finished",
            Self::GymRoutineSaved => "gym_routine_saved",
            Self::GymBodyweightSaved => "gym_bodyweight_saved",
            Self::GymAskStarted => "gym_ask_started",
        }
    }

    pub fn product(self) -> Product {
        match self {
            Self::Birth
            | Self::RoadmapBoardComplete
            | Self::RoadmapBoardEdit
            | Self::RoadmapCoachTurn => Product::Roadmap,
            Self::JournalLineSaved | Self::JournalTalkStarted => Product::Journal,
            Self::GymSessionStarted
            | Self::GymSetLogged
            | Self::GymSessionFinished
            | Self::GymRoutineSaved
            | Self::GymBodyweightSaved
            | Self::GymAskStarted => Product::Gym,
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|event| event.as_str() == name)
    }
}

// What a feedback kept in the backend's `feedback` table is, by the name `feedback_kept` in the database gives it from its
// context, the same three as the accounts service's `accounts.feedback` line names (spec §3.2): a report on a public
// roadmap, a report on an answer of Coach's, and every other.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Feedback {
    RoadmapReport,
    CoachAnswer,
    Other,
}

impl Feedback {
    pub const ALL: [Self; 3] = [Self::RoadmapReport, Self::CoachAnswer, Self::Other];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::RoadmapReport => "roadmap-report",
            Self::CoachAnswer => "coach-answer",
            Self::Other => "other",
        }
    }
}

// A named quantity together with its subject (spec §4), so a metric cannot be named with a subject it does not have.
// `Unknown` is a metric or subject this build no longer knows, as an alert an earlier build kept is loaded: no rule
// watches it and no source gives it, so its alert is retired.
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
    EventsCounted(Event),
    OnePaying,
    OnePeriodsStarted,
    OnePeriodsRefunded,
    FeedbackKept(Feedback),
    Unknown,
}

impl Metric {
    // Every metric with each of its subjects, in the order spec §4 lists them; never `Unknown`. A variant added to the
    // enum is added here.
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
        metrics.extend(Event::ALL.map(Self::EventsCounted));
        metrics.extend([
            Self::OnePaying,
            Self::OnePeriodsStarted,
            Self::OnePeriodsRefunded,
        ]);
        metrics.extend(Feedback::ALL.map(Self::FeedbackKept));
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
            Self::EventsCounted(_) => "events.counted",
            Self::OnePaying => "one.paying",
            Self::OnePeriodsStarted => "one.periods_started",
            Self::OnePeriodsRefunded => "one.periods_refunded",
            Self::FeedbackKept(_) => "feedback.kept",
            Self::Unknown => "unknown",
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
            Self::EventsCounted(event) => Some(event.as_str()),
            Self::FeedbackKept(feedback) => Some(feedback.as_str()),
            Self::BackgroundHourUsed
            | Self::AccountsCreated
            | Self::OnePaying
            | Self::OnePeriodsStarted
            | Self::OnePeriodsRefunded
            | Self::Unknown => None,
        }
    }

    pub fn unit(self) -> Option<Unit> {
        match self {
            Self::PoolSpent(_)
            | Self::PoolHeld(_)
            | Self::PoolLimit(_)
            | Self::FuseSpent(_)
            | Self::BackgroundHourUsed => Some(Unit::NanoUsd),
            Self::PoolResetsAt(_) => Some(Unit::Ms),
            Self::FusePaused(_) => Some(Unit::Flag),
            Self::AccountsCreated
            | Self::AccountsActive(_)
            | Self::EventsCounted(_)
            | Self::OnePaying
            | Self::OnePeriodsStarted
            | Self::OnePeriodsRefunded
            | Self::FeedbackKept(_) => Some(Unit::Count),
            Self::Unknown => None,
        }
    }

    // A closed day's count (spec §3.2): kept once in day_counts, standing at the instant its day closed in the owner's
    // time zone. Every other metric is a sample, standing at the instant of the reading that took it.
    pub fn counts_a_day(self) -> bool {
        matches!(
            self,
            Self::AccountsCreated
                | Self::AccountsActive(_)
                | Self::OnePeriodsStarted
                | Self::OnePeriodsRefunded
                | Self::FeedbackKept(_)
        )
    }

    // How a UTC day of the metric's samples is kept as its daily row (spec §4).
    pub fn daily(self) -> Daily {
        match self {
            Self::EventsCounted(_) => Daily::Sum,
            _ => Daily::Last,
        }
    }

    // The source whose readings give the metric.
    pub fn source(self) -> Option<Source> {
        match self {
            Self::PoolSpent(_)
            | Self::PoolHeld(_)
            | Self::PoolLimit(_)
            | Self::PoolResetsAt(_)
            | Self::FusePaused(_)
            | Self::FuseSpent(_)
            | Self::BackgroundHourUsed => Some(Source::Ai),
            Self::AccountsCreated
            | Self::AccountsActive(_)
            | Self::EventsCounted(_)
            | Self::OnePaying
            | Self::OnePeriodsStarted
            | Self::OnePeriodsRefunded
            | Self::FeedbackKept(_) => Some(Source::Backend),
            Self::Unknown => None,
        }
    }
}

// A daily row holds a level's last value of the day, or the day's sum of a count of what happened, such as each step's
// count of events.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Daily {
    Last,
    Sum,
}

// What a retention pass at an instant may do to samples (spec §4): roll each whole UTC day that ended DAILY_SETTLE before
// it, by `rolled_by`, into its daily row, and delete the samples of whole UTC days that ended by `cutoff`, the start of
// the UTC day SAMPLE_RETENTION ago.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Retention {
    pub rolled_by: UnixMillis,
    pub cutoff: UnixMillis,
}

impl Retention {
    pub fn at(now: UnixMillis) -> Self {
        let span = |duration: Duration| i64::try_from(duration.as_millis()).unwrap_or(i64::MAX);
        let start_of_day = |at: i64| at.div_euclid(UTC_DAY_MS) * UTC_DAY_MS;
        Self {
            rolled_by: UnixMillis(now.0.saturating_sub(span(DAILY_SETTLE))),
            cutoff: UnixMillis(start_of_day(now.0.saturating_sub(span(SAMPLE_RETENTION)))),
        }
    }
}

// One value of one metric (spec D-4). It stands at the instant of the reading that produced it, except a closed day's
// count, which stands at the instant its day closed in the owner's time zone (`ClosedDay`).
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

    pub fn count(metric: Metric, count: i64) -> Self {
        Self {
            metric,
            value: count,
        }
    }
}

// Why a reading failed, or, for `AmbiguousBudget`, why it left a pool unread, from a closed set: never a URL, a secret,
// a time zone or what the source answered (spec §11). A database tells its refusals by `Sqlstate` alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Cause {
    Timeout,
    Connect,
    Status(u16),
    Sqlstate(Sqlstate),
    Decode,
    AmbiguousBudget,
}

impl fmt::Display for Cause {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Timeout => formatter.write_str("timeout"),
            Self::Connect => formatter.write_str("connect"),
            Self::Status(code) => write!(formatter, "status_{code}"),
            Self::Sqlstate(code) => formatter.write_str(code.as_str()),
            Self::Decode => formatter.write_str("decode"),
            Self::AmbiguousBudget => formatter.write_str("ambiguous_budget"),
        }
    }
}

// PostgreSQL's five-character code for an error, such as `42703` for a column that does not exist or `57P01` for a
// session the server ended: digits and capital letters from the set PostgreSQL defines, never the error's message.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Sqlstate([u8; 5]);

impl Sqlstate {
    pub fn parse(code: &str) -> Option<Self> {
        let code: [u8; 5] = code.as_bytes().try_into().ok()?;
        code.iter()
            .all(|byte| byte.is_ascii_digit() || byte.is_ascii_uppercase())
            .then_some(Self(code))
    }

    pub fn as_str(&self) -> &str {
        std::str::from_utf8(&self.0).unwrap_or("00000")
    }
}

// One read of one source at one instant: what the source answered, or the cause it failed (spec D-2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reading {
    pub source: Source,
    pub at: UnixMillis,
    pub outcome: Result<Answer, Cause>,
}

// What a source answered: its samples at the reading's instant; from the AI service, the pools it left unread because
// two of their budgets hold the instant (spec §3.1), which keep no sample from this reading and make it partial; from the
// backend, the closed days it counted and the step its cursor over events took (spec §3.2), each of which is kept once.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Answer {
    pub samples: Vec<Sample>,
    pub ambiguous: Vec<Pool>,
    pub days: Vec<CountedDay>,
    pub events: Option<EventStep>,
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
    use super::{
        Cause, CivilDate, DAILY_SETTLE, Daily, Event, Metric, Pool, Product, Provider, ReadState,
        Retention, SAMPLE_RETENTION, Source, Sqlstate, UnixMillis,
    };
    use crate::{ClosedDay, CountedDay, Day};
    use std::time::Duration;

    #[test]
    fn a_day_from_the_epoch_shows_as_its_gregorian_date_across_leap_days_and_before_the_epoch() {
        let shown: Vec<String> = [0, 20_796, 19_782, 19_783, 11_016, -1, -719_468]
            .map(|day| CivilDate(day).to_string())
            .into();

        assert_eq!(
            (shown, Day(20_796).to_string()),
            (
                [
                    "1970-01-01",
                    "2026-12-09",
                    "2024-02-29",
                    "2024-03-01",
                    "2000-02-29",
                    "1969-12-31",
                    "0000-03-01"
                ]
                .map(str::to_owned)
                .into(),
                "2026-12-09".to_owned()
            )
        );
    }

    #[test]
    fn each_metric_names_its_key_subject_unit_and_source_as_the_spec_lists_them() {
        let named: Vec<(&str, Option<&str>, &str, &str)> = Metric::every()
            .iter()
            .map(|metric| {
                (
                    metric.key(),
                    metric.subject(),
                    metric.unit().unwrap().as_str(),
                    metric.source().unwrap().as_str(),
                )
            })
            .collect();

        let pool = |subject| {
            [
                ("ai.pool.spent", Some(subject), "nano_usd", "ai"),
                ("ai.pool.held", Some(subject), "nano_usd", "ai"),
                ("ai.pool.limit", Some(subject), "nano_usd", "ai"),
                ("ai.pool.resets_at", Some(subject), "ms", "ai"),
            ]
        };
        let fuse = |subject| {
            [
                ("ai.fuse.paused", Some(subject), "flag", "ai"),
                ("ai.fuse.spent", Some(subject), "nano_usd", "ai"),
            ]
        };
        let expected: Vec<(&str, Option<&str>, &str, &str)> = [
            pool("free_day").as_slice(),
            &pool("free_month"),
            &pool("background_day"),
            &pool("background_month"),
            &fuse("anthropic"),
            &fuse("openai"),
            &[("ai.background_hour.used", None, "nano_usd", "ai")],
            &[("accounts.created", None, "count", "backend")],
            &[
                ("accounts.active", Some("roadmap"), "count", "backend"),
                ("accounts.active", Some("journal"), "count", "backend"),
                ("accounts.active", Some("gym"), "count", "backend"),
            ],
            &[
                ("events.counted", Some("birth"), "count", "backend"),
                (
                    "events.counted",
                    Some("roadmap_board_complete"),
                    "count",
                    "backend",
                ),
                (
                    "events.counted",
                    Some("roadmap_board_edit"),
                    "count",
                    "backend",
                ),
                (
                    "events.counted",
                    Some("roadmap_coach_turn"),
                    "count",
                    "backend",
                ),
                (
                    "events.counted",
                    Some("journal_line_saved"),
                    "count",
                    "backend",
                ),
                (
                    "events.counted",
                    Some("journal_talk_started"),
                    "count",
                    "backend",
                ),
                (
                    "events.counted",
                    Some("gym_session_started"),
                    "count",
                    "backend",
                ),
                ("events.counted", Some("gym_set_logged"), "count", "backend"),
                (
                    "events.counted",
                    Some("gym_session_finished"),
                    "count",
                    "backend",
                ),
                (
                    "events.counted",
                    Some("gym_routine_saved"),
                    "count",
                    "backend",
                ),
                (
                    "events.counted",
                    Some("gym_bodyweight_saved"),
                    "count",
                    "backend",
                ),
                (
                    "events.counted",
                    Some("gym_ask_started"),
                    "count",
                    "backend",
                ),
            ],
            &[
                ("one.paying", None, "count", "backend"),
                ("one.periods_started", None, "count", "backend"),
                ("one.periods_refunded", None, "count", "backend"),
                ("feedback.kept", Some("roadmap-report"), "count", "backend"),
                ("feedback.kept", Some("coach-answer"), "count", "backend"),
                ("feedback.kept", Some("other"), "count", "backend"),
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
    fn each_allowlisted_event_name_belongs_to_one_product_and_parses_back_to_itself() {
        let named: Vec<(&str, &str)> = Event::ALL
            .iter()
            .map(|event| (event.as_str(), event.product().as_str()))
            .collect();

        assert_eq!(
            named,
            [
                ("birth", "roadmap"),
                ("roadmap_board_complete", "roadmap"),
                ("roadmap_board_edit", "roadmap"),
                ("roadmap_coach_turn", "roadmap"),
                ("journal_line_saved", "journal"),
                ("journal_talk_started", "journal"),
                ("gym_session_started", "gym"),
                ("gym_set_logged", "gym"),
                ("gym_session_finished", "gym"),
                ("gym_routine_saved", "gym"),
                ("gym_bodyweight_saved", "gym"),
                ("gym_ask_started", "gym"),
            ]
        );
        assert_eq!(
            Event::ALL.map(|event| Event::parse(event.as_str())),
            Event::ALL.map(Some)
        );
        assert_eq!(
            [
                "Birth",
                "birth ",
                "roadmap_board_create",
                "gym_screen_viewed",
                "subscription_started",
                "app_started",
                ""
            ]
            .map(Event::parse),
            [None; 7]
        );
        assert!(Event::ALL.iter().all(|event| {
            event
                .as_str()
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte == b'_')
        }));
    }

    #[test]
    fn a_cause_reads_as_its_closed_label_and_a_sqlstate_only_as_five_digits_or_capitals() {
        let code = |text| Sqlstate::parse(text).map(|code| Cause::Sqlstate(code).to_string());

        assert_eq!(
            [
                Cause::Timeout,
                Cause::Connect,
                Cause::Status(401),
                Cause::Decode,
                Cause::AmbiguousBudget
            ]
            .map(|cause| cause.to_string()),
            [
                "timeout",
                "connect",
                "status_401",
                "decode",
                "ambiguous_budget"
            ]
        );
        assert_eq!(
            ["42703", "57P01", "28P01"].map(code),
            ["42703", "57P01", "28P01"].map(|text| Some(text.to_owned()))
        );
        assert_eq!(
            ["4270", "427030", "57p01", "42 03", "ab\u{e9}"].map(code),
            [None, None, None, None, None]
        );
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
                Metric::parse("events.counted", None),
                Metric::parse("events.counted", Some("gym")),
                Metric::parse("events.counted", Some("gym_screen_viewed")),
                Metric::parse("accounts.active", Some("birth")),
            ],
            [None; 13]
        );
        assert_eq!(
            Metric::parse("events.counted", Some("journal_line_saved")),
            Some(Metric::EventsCounted(Event::JournalLineSaved))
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

    #[test]
    fn the_metrics_counted_by_the_day_are_those_a_counted_day_holds_and_only_events_are_summed_by_day()
     {
        let day = CountedDay::new(
            ClosedDay {
                day: Day(20_000),
                closes_at: UnixMillis(0),
            },
            1,
            |_| 2,
            3,
            4,
            |_| 5,
        );
        let counted: Vec<Metric> = day.samples.iter().map(|sample| sample.metric).collect();
        let summed: Vec<Metric> = Metric::every()
            .into_iter()
            .filter(|metric| metric.daily() == Daily::Sum)
            .collect();

        assert_eq!(
            Metric::every()
                .into_iter()
                .filter(|metric| metric.counts_a_day())
                .collect::<Vec<_>>(),
            counted
        );
        assert_eq!(summed, Event::ALL.map(Metric::EventsCounted).to_vec());
    }

    #[test]
    fn retention_keeps_every_sample_of_a_utc_day_until_it_ended_sample_retention_ago_and_rolls_a_day_an_hour_after_it_ends()
     {
        // 2026-12-09 13:00 UTC, and the UTC midnight that began 2026-11-04, 35 days and 13 hours before it.
        let afternoon = UnixMillis(1_796_821_200_000);
        let midnight = UnixMillis(1_796_774_400_000);
        let hour = 3_600_000;

        assert_eq!(
            [Retention::at(afternoon), Retention::at(midnight)],
            [
                Retention {
                    rolled_by: UnixMillis(afternoon.0 - hour),
                    cutoff: UnixMillis(1_793_750_400_000),
                },
                Retention {
                    rolled_by: UnixMillis(midnight.0 - hour),
                    cutoff: UnixMillis(1_793_750_400_000),
                },
            ]
        );
        assert_eq!(
            (SAMPLE_RETENTION, DAILY_SETTLE),
            (Duration::from_secs(35 * 86_400), Duration::from_secs(3_600))
        );
    }
}

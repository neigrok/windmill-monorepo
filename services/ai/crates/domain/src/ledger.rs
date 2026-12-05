use crate::{NanoUsd, Period};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StaticCode {
    Ok,
    InvalidRequest,
    Conflict,
    NotFound,
    CallUnknown,
    DeviceBound,
    FundingRequired,
    ConcurrencyExhausted,
    SubjectExhausted,
    FreeMonthExhausted,
    FreeDayExhausted,
    BackgroundExhausted,
    RateLimited,
    Busy,
    Paused,
    BackgroundHour,
    AccountingUnavailable,
    ProviderRejected,
    ProviderUnavailable,
    ProviderFailed,
    OwnerGrantCap,
    BindingContradiction,
    ResultGone,
    PictureGone,
    SessionLimit,
    Idle,
    WentAway,
    Restarting,
    TooLarge,
    UnpricedUsage,
    Draining,
    ArrivalsFull,
    WaitingFull,
    BodiesFull,
    ShareFull,
    AnswersFull,
    BodyBroken,
    CallIdMalformed,
}

impl StaticCode {
    pub fn parse(value: &str) -> Result<Self, Self> {
        [
            Self::Ok,
            Self::InvalidRequest,
            Self::Conflict,
            Self::NotFound,
            Self::CallUnknown,
            Self::DeviceBound,
            Self::FundingRequired,
            Self::ConcurrencyExhausted,
            Self::SubjectExhausted,
            Self::FreeMonthExhausted,
            Self::FreeDayExhausted,
            Self::BackgroundExhausted,
            Self::RateLimited,
            Self::Busy,
            Self::Paused,
            Self::BackgroundHour,
            Self::AccountingUnavailable,
            Self::ProviderRejected,
            Self::ProviderUnavailable,
            Self::ProviderFailed,
            Self::OwnerGrantCap,
            Self::BindingContradiction,
            Self::ResultGone,
            Self::PictureGone,
            Self::SessionLimit,
            Self::Idle,
            Self::WentAway,
            Self::Restarting,
            Self::TooLarge,
            Self::UnpricedUsage,
            Self::Draining,
            Self::ArrivalsFull,
            Self::WaitingFull,
            Self::BodiesFull,
            Self::ShareFull,
            Self::AnswersFull,
            Self::BodyBroken,
            Self::CallIdMalformed,
        ]
        .into_iter()
        .find(|code| code.as_str() == value)
        .ok_or(Self::InvalidRequest)
    }
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::InvalidRequest => "invalid_request",
            Self::Conflict => "conflict",
            Self::NotFound => "not_found",
            Self::CallUnknown => "call_unknown",
            Self::DeviceBound => "device_bound",
            Self::FundingRequired => "funding_required",
            Self::ConcurrencyExhausted => "concurrency_exhausted",
            Self::SubjectExhausted => "subject_exhausted",
            Self::FreeMonthExhausted => "free_month_exhausted",
            Self::FreeDayExhausted => "free_day_exhausted",
            Self::BackgroundExhausted => "background_exhausted",
            Self::RateLimited => "rate_limited",
            Self::Busy => "busy",
            Self::Paused => "paused",
            Self::BackgroundHour => "background_hour",
            Self::AccountingUnavailable => "accounting_unavailable",
            Self::ProviderRejected => "provider_rejected",
            Self::ProviderUnavailable => "provider_unavailable",
            Self::ProviderFailed => "provider_failed",
            Self::OwnerGrantCap => "owner_grant_cap",
            Self::BindingContradiction => "binding_contradiction",
            Self::ResultGone => "result_gone",
            Self::PictureGone => "picture_gone",
            Self::SessionLimit => "session_limit",
            Self::Idle => "idle",
            Self::WentAway => "went_away",
            Self::Restarting => "restarting",
            Self::TooLarge => "too_large",
            Self::UnpricedUsage => "unpriced_usage",
            Self::Draining => "draining",
            Self::ArrivalsFull => "arrivals_full",
            Self::WaitingFull => "waiting_full",
            Self::BodiesFull => "bodies_full",
            Self::ShareFull => "share_full",
            Self::AnswersFull => "answers_full",
            Self::BodyBroken => "body_broken",
            Self::CallIdMalformed => "call_id_malformed",
        }
    }

    pub fn wire(self) -> Self {
        match self {
            Self::BackgroundHour => Self::Paused,
            Self::Draining
            | Self::ArrivalsFull
            | Self::WaitingFull
            | Self::BodiesFull
            | Self::ShareFull
            | Self::AnswersFull => Self::Busy,
            Self::BodyBroken | Self::CallIdMalformed => Self::InvalidRequest,
            code => code,
        }
    }

    pub fn answers_allowance(self) -> bool {
        !matches!(
            self.wire(),
            Self::RateLimited | Self::Busy | Self::AccountingUnavailable
        ) && self != Self::CallIdMalformed
    }

    pub fn reason(self) -> Option<&'static str> {
        match self {
            Self::Busy => Some("process"),
            Self::Draining => Some("draining"),
            Self::ArrivalsFull => Some("arrivals"),
            Self::WaitingFull => Some("waiting"),
            Self::BodiesFull => Some("bodies"),
            Self::ShareFull => Some("share"),
            Self::AnswersFull => Some("answers"),
            Self::BodyBroken => Some("body_broken"),
            Self::CallIdMalformed => Some("call_id"),
            _ => None,
        }
    }

    pub fn ceiling(self) -> Option<&'static str> {
        match self {
            Self::Paused => Some("fuse"),
            Self::BackgroundHour => Some("background_hour"),
            _ => None,
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub enum Principal {
    Installation(String),
    Account(String),
}

impl Principal {
    pub fn new(kind: &str, id: String) -> Result<Self, StaticCode> {
        if id.is_empty() || id.len() > 256 || id.chars().any(char::is_control) {
            return Err(StaticCode::InvalidRequest);
        }
        match kind {
            "installation" => Ok(Self::Installation(id)),
            "account" => Ok(Self::Account(id)),
            _ => Err(StaticCode::InvalidRequest),
        }
    }

    pub fn kind(&self) -> &'static str {
        match self {
            Self::Installation(_) => "installation",
            Self::Account(_) => "account",
        }
    }
    pub fn id(&self) -> &str {
        match self {
            Self::Installation(id) | Self::Account(id) => id,
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct CallerId(String);

impl CallerId {
    pub fn new(value: String) -> Result<Self, StaticCode> {
        if !(22..=64).contains(&value.len())
            || !value
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
        {
            return Err(StaticCode::InvalidRequest);
        }
        Ok(Self(value))
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Attempt(String);

impl Attempt {
    pub fn new(token: String) -> Self {
        Self(token)
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plan {
    None,
    One,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tier {
    Anonymous,
    Free,
    One,
    Background,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Capability {
    Text,
    Transcription,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelClass {
    Large,
    Medium,
    Small,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provider {
    Anthropic,
    OpenAi,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Client {
    Ios,
    Android,
    Web,
    Server,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallState {
    Reserved,
    Dispatched,
    Settled,
    Unconsumed,
    Assumed,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    Completed,
    ToolCalls,
    Truncated,
    Declined,
    Cut,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GrantSource {
    Subscription,
    Owner,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GrantOutcome {
    Ok,
    Replay,
    Recorded,
    Conflict,
    NotFound,
}

impl GrantOutcome {
    pub fn answer(self) -> &'static str {
        match self {
            Self::Recorded => Self::Replay.as_str(),
            _ => self.as_str(),
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AllowancePeriod {
    Lifetime,
    CalendarMonthUtc,
    BillingPeriod,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BudgetKind {
    Installation,
    AccountMonth,
    FreeMonth,
    FreeDay,
    Grant,
    BackgroundAccountMonth,
    BackgroundMonth,
    BackgroundDay,
}

macro_rules! labels {
    ($kind:ty, $($variant:path => $label:literal),+ $(,)?) => {
        impl $kind {
            pub const fn as_str(self) -> &'static str { match self { $($variant => $label),+ } }
            pub fn parse(value: &str) -> Result<Self, StaticCode> { match value { $($label => Ok($variant),)+ _ => Err(StaticCode::InvalidRequest) } }
        }
    };
}
labels!(Plan, Plan::None => "none", Plan::One => "one");
labels!(Tier, Tier::Anonymous => "anonymous", Tier::Free => "free", Tier::One => "one", Tier::Background => "background");
labels!(Capability, Capability::Text => "text", Capability::Transcription => "transcription");
labels!(ModelClass, ModelClass::Large => "large", ModelClass::Medium => "medium", ModelClass::Small => "small");
labels!(Provider, Provider::Anthropic => "anthropic", Provider::OpenAi => "openai");
labels!(Client, Client::Ios => "ios", Client::Android => "android", Client::Web => "web", Client::Server => "server");
labels!(CallState, CallState::Reserved => "reserved", CallState::Dispatched => "dispatched", CallState::Settled => "settled", CallState::Unconsumed => "unconsumed", CallState::Assumed => "assumed");
labels!(Stop, Stop::Completed => "completed", Stop::ToolCalls => "tool_calls", Stop::Truncated => "truncated", Stop::Declined => "declined", Stop::Cut => "cut");
labels!(GrantSource, GrantSource::Subscription => "subscription", GrantSource::Owner => "owner");
labels!(GrantOutcome, GrantOutcome::Ok => "ok", GrantOutcome::Replay => "replay", GrantOutcome::Recorded => "recorded_start", GrantOutcome::Conflict => "conflict", GrantOutcome::NotFound => "not_found");
labels!(AllowancePeriod, AllowancePeriod::Lifetime => "lifetime", AllowancePeriod::CalendarMonthUtc => "calendar_month_utc", AllowancePeriod::BillingPeriod => "billing_period");
labels!(BudgetKind, BudgetKind::Installation => "installation", BudgetKind::AccountMonth => "account_month", BudgetKind::FreeMonth => "free_month", BudgetKind::FreeDay => "free_day", BudgetKind::Grant => "grant", BudgetKind::BackgroundAccountMonth => "background_account_month", BudgetKind::BackgroundMonth => "background_month", BudgetKind::BackgroundDay => "background_day");

impl CallState {
    pub fn is_open(self) -> bool {
        matches!(self, Self::Reserved | Self::Dispatched)
    }
}

impl BudgetKind {
    pub const SHARED: [Self; 4] = [
        Self::FreeMonth,
        Self::FreeDay,
        Self::BackgroundMonth,
        Self::BackgroundDay,
    ];

    pub fn tier(self) -> Option<Tier> {
        match self {
            Self::Installation => Some(Tier::Anonymous),
            Self::AccountMonth => Some(Tier::Free),
            Self::BackgroundAccountMonth => Some(Tier::Background),
            Self::FreeMonth
            | Self::FreeDay
            | Self::Grant
            | Self::BackgroundMonth
            | Self::BackgroundDay => None,
        }
    }

    pub fn refusal(self) -> StaticCode {
        match self {
            Self::FreeMonth => StaticCode::FreeMonthExhausted,
            Self::FreeDay => StaticCode::FreeDayExhausted,
            Self::BackgroundMonth | Self::BackgroundDay => StaticCode::BackgroundExhausted,
            Self::Installation
            | Self::AccountMonth
            | Self::Grant
            | Self::BackgroundAccountMonth => StaticCode::SubjectExhausted,
        }
    }
}

#[derive(Clone)]
pub struct Identity {
    pub principal: Principal,
    pub plan: Plan,
    pub owner_grant: bool,
    pub installation: Option<String>,
    pub client: Client,
}

impl Identity {
    pub fn background(&self) -> bool {
        self.client == Client::Server
    }

    pub fn named_principals(&self) -> Vec<Principal> {
        match (&self.principal, &self.installation) {
            (Principal::Account(_), Some(installation)) => vec![
                self.principal.clone(),
                Principal::Installation(installation.clone()),
            ],
            _ => vec![self.principal.clone()],
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TokenUsage {
    pub input: u64,
    pub output: u64,
    pub cache_write: u64,
    pub cache_write_1h: u64,
    pub cache_read: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelRoute {
    pub provider: Provider,
    pub model: String,
    pub served: ModelClass,
}

#[derive(Clone, Copy, Debug)]
pub struct TextBudget {
    pub input_tokens: u64,
    pub max_tokens: u32,
    pub min_tokens: Option<u32>,
    pub cache: bool,
}

#[derive(Clone, Debug)]
pub enum Reservation {
    Text(TextBudget),
    Transcription,
}

impl Reservation {
    pub fn capability(&self) -> Capability {
        match self {
            Self::Text(_) => Capability::Text,
            Self::Transcription => Capability::Transcription,
        }
    }
}

#[derive(Clone)]
pub struct Admission {
    pub attempt: Attempt,
    pub identity: Identity,
    pub caller_id: CallerId,
    pub label: String,
    pub requested: ModelClass,
    pub expected_route: ModelRoute,
    pub reservation: Reservation,
}

#[derive(Clone)]
pub struct Call {
    pub id: i64,
    pub principal: Principal,
    pub caller_id: CallerId,
    pub capability: Capability,
    pub tier: Tier,
    pub requested: ModelClass,
    pub route: ModelRoute,
    pub price_version: String,
    pub label: String,
    pub client: Client,
    pub state: CallState,
    pub reservation: NanoUsd,
    pub charged: Option<NanoUsd>,
    pub original_charge: Option<NanoUsd>,
    pub max_tokens: Option<u32>,
    pub usage: Option<TokenUsage>,
    pub audio_bytes: u64,
    pub audio_seconds: u64,
    pub turns: u32,
    pub slices: u32,
    pub provider_request_id: Option<String>,
    pub stop: Option<Stop>,
    pub code: Option<StaticCode>,
    pub created_at: i64,
    pub ended_at: Option<i64>,
}

pub enum AdmissionOutcome {
    Admitted(Call),
    Existing(Call),
}

#[derive(Clone, Debug)]
pub struct Allowance {
    pub tier: Tier,
    pub period: AllowancePeriod,
    pub limit: NanoUsd,
    pub used: NanoUsd,
    pub reserved: NanoUsd,
    pub remaining: NanoUsd,
    pub resets_at: Option<i64>,
    pub budget_resets_at: Option<i64>,
    pub code: StaticCode,
    pub text: [ModelClass; 3],
    pub transcription: bool,
}

#[derive(Clone, Copy, Debug)]
pub enum Charge {
    Usage(TokenUsage),
    Audio {
        bytes: u64,
        seconds: u64,
        turns: u32,
    },
    Unconsumed,
    Assumed,
}

#[derive(Clone)]
pub struct Settlement {
    pub charge: Charge,
    pub stop: Option<Stop>,
    pub code: Option<StaticCode>,
    pub provider_request_id: Option<String>,
}

#[derive(Clone, Debug)]
pub struct SettlementOutcome {
    pub state: CallState,
    pub charged: NanoUsd,
    pub excess: NanoUsd,
    pub replay: bool,
    pub legs: u32,
}

#[derive(Clone, Debug)]
pub struct LiveProgress {
    pub slice: u32,
    pub audio_bytes: u64,
    pub audio_seconds: u64,
    pub turns: u32,
}

pub struct Fund {
    pub reference: String,
    pub account_id: String,
    pub plan: Plan,
    pub period: Period,
}

#[derive(Clone)]
pub struct Grant {
    pub id: i64,
    pub reference: String,
    pub account_id: String,
    pub source: GrantSource,
    pub requested_start: Option<i64>,
    pub period: Period,
    pub closed_at: Option<i64>,
    pub budget_id: i64,
    pub amount: NanoUsd,
    pub spent: NanoUsd,
    pub held: NanoUsd,
}

impl Grant {
    pub fn in_force(&self, now: i64) -> bool {
        self.period.start <= now && now < self.expiry()
    }

    pub fn expiry(&self) -> i64 {
        self.closed_at
            .map_or(self.period.end, |closed_at| closed_at.min(self.period.end))
    }

    pub fn budget(&self) -> Budget {
        Budget {
            id: Some(self.budget_id),
            kind: BudgetKind::Grant,
            pool: None,
            period: Some(self.period),
            limit: self.amount,
            spent: self.spent,
            held: self.held,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum LedgerEvent {
    Threshold {
        budget_id: i64,
        kind: BudgetKind,
        limit: NanoUsd,
        percent: u8,
    },
    OwnerGrant {
        outcome: &'static str,
    },
    InstallationBind {
        outcome: &'static str,
    },
    SweepEnd {
        call_id: i64,
        state: CallState,
    },
    SweepFailed {
        call_id: i64,
        code: StaticCode,
        cause: Option<String>,
    },
    ThresholdUnreadable,
}

#[derive(Clone, Debug, Default)]
pub struct Preparation {
    pub events: Vec<LedgerEvent>,
}

#[derive(Clone, Debug)]
pub struct Budget {
    pub id: Option<i64>,
    pub kind: BudgetKind,
    pub pool: Option<String>,
    pub period: Option<Period>,
    pub limit: NanoUsd,
    pub spent: NanoUsd,
    pub held: NanoUsd,
}

impl Budget {
    pub const THRESHOLDS: [u8; 3] = [50, 80, 95];

    pub fn thresholds_reached(&self) -> Vec<u8> {
        let used = i128::from(self.spent.nanos()) + i128::from(self.held.nanos());
        Self::THRESHOLDS
            .into_iter()
            .filter(|percent| used * 100 >= i128::from(self.limit.nanos()) * i128::from(*percent))
            .collect()
    }
}

#[derive(Clone, Debug)]
pub struct Balance {
    pub kind: BudgetKind,
    pub limit: NanoUsd,
    pub spent: NanoUsd,
    pub held: NanoUsd,
    pub remaining: NanoUsd,
    pub resets_at: Option<i64>,
}

impl Balance {
    pub fn of(budget: &Budget) -> Result<Self, StaticCode> {
        Ok(Self {
            kind: budget.kind,
            limit: budget.limit,
            spent: budget.spent,
            held: budget.held,
            remaining: budget.limit.remaining(budget.spent, budget.held)?,
            resets_at: budget.period.map(|period| period.end),
        })
    }
}

pub struct PrincipalLedger {
    pub budgets: Vec<Budget>,
    pub grants: Vec<Grant>,
    pub installations: Vec<String>,
    pub calls: Vec<Call>,
}

#[derive(Clone, Debug)]
pub struct ProviderFuse {
    pub provider: Provider,
    pub spent: NanoUsd,
    pub limit: NanoUsd,
    pub paused: bool,
}
#[derive(Clone, Debug)]
pub struct BackgroundCeiling {
    pub spent: NanoUsd,
    pub held: NanoUsd,
    pub limit: NanoUsd,
}
impl BackgroundCeiling {
    pub fn remaining(&self) -> Result<NanoUsd, StaticCode> {
        self.limit.remaining(self.spent, self.held)
    }
}
#[derive(Clone, Debug)]
pub struct SharedLedger {
    pub budgets: Vec<Budget>,
    pub fuses: Vec<ProviderFuse>,
    pub background_hour: BackgroundCeiling,
}
#[derive(Clone, Debug, Default)]
pub struct SweepOutcome {
    pub failures: Vec<LedgerEvent>,
    pub deleted: u64,
}

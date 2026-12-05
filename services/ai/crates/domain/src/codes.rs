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

macro_rules! labels {
    ($kind:ty, $($variant:path => $label:literal),+ $(,)?) => {
        impl $kind {
            pub const fn as_str(self) -> &'static str { match self { $($variant => $label),+ } }
            pub fn parse(value: &str) -> Result<Self, $crate::StaticCode> { match value { $($label => Ok($variant),)+ _ => Err($crate::StaticCode::InvalidRequest) } }
        }
    };
}
pub(crate) use labels;

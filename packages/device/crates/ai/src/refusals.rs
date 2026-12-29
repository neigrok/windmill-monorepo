// Why the backend's door signed no pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PassRefusal {
    InvalidRequest,
    Unauthenticated,
    InvalidInstallation,
    DeviceBound,
    ClientUpdateRequired,
    AnonymousAiUnavailable,
    RateLimited,
    Unavailable,
    UntrustedOrigin,
    UnsupportedMediaType,
    // This server has no such door.
    NotFound,
    // A failure in front of the door, which names no reason.
    Proxy,
    // An answer that nobody can read, or credentials of the phone's that it could not.
    Unreadable,
}

impl PassRefusal {
    pub const ALL: [PassRefusal; 13] = [
        PassRefusal::InvalidRequest,
        PassRefusal::Unauthenticated,
        PassRefusal::InvalidInstallation,
        PassRefusal::DeviceBound,
        PassRefusal::ClientUpdateRequired,
        PassRefusal::AnonymousAiUnavailable,
        PassRefusal::RateLimited,
        PassRefusal::Unavailable,
        PassRefusal::UntrustedOrigin,
        PassRefusal::UnsupportedMediaType,
        PassRefusal::NotFound,
        PassRefusal::Proxy,
        PassRefusal::Unreadable,
    ];

    pub fn new(code: &str) -> Option<PassRefusal> {
        PassRefusal::ALL.into_iter().find(|refusal| refusal.code() == code)
    }

    pub fn code(self) -> &'static str {
        match self {
            PassRefusal::InvalidRequest => "invalid_request",
            PassRefusal::Unauthenticated => "unauthenticated",
            PassRefusal::InvalidInstallation => "invalid_installation",
            PassRefusal::DeviceBound => "device_bound",
            PassRefusal::ClientUpdateRequired => "client-update-required",
            PassRefusal::AnonymousAiUnavailable => "anonymous_ai_unavailable",
            PassRefusal::RateLimited => "rate_limited",
            PassRefusal::Unavailable => "unavailable",
            PassRefusal::UntrustedOrigin => "untrusted-origin",
            PassRefusal::UnsupportedMediaType => "unsupported-media-type",
            PassRefusal::NotFound => "not-found",
            PassRefusal::Proxy => "proxy-5xx",
            PassRefusal::Unreadable => "invalid-answer",
        }
    }

    // The refusal by a code of the pass's door, or of the one that gives the installation it is asked with.
    pub(crate) fn at_door(code: &str) -> Option<PassRefusal> {
        match code {
            "installation_rate_limited" => Some(PassRefusal::RateLimited),
            "ai_accounting_unavailable" => Some(PassRefusal::Unavailable),
            "invalid_client_address" => Some(PassRefusal::InvalidRequest),
            code => PassRefusal::new(code),
        }
    }

    // What the door answers it with. None for those that are the phone's own word.
    pub fn status(self) -> Option<u16> {
        match self {
            PassRefusal::InvalidRequest => Some(400),
            PassRefusal::Unauthenticated | PassRefusal::InvalidInstallation => Some(401),
            PassRefusal::UntrustedOrigin => Some(403),
            PassRefusal::DeviceBound => Some(409),
            PassRefusal::UnsupportedMediaType => Some(415),
            PassRefusal::ClientUpdateRequired => Some(426),
            PassRefusal::RateLimited => Some(429),
            PassRefusal::AnonymousAiUnavailable | PassRefusal::Unavailable => Some(503),
            PassRefusal::NotFound | PassRefusal::Proxy | PassRefusal::Unreadable => None,
        }
    }

    // Whether the same door may sign one a little later.
    pub fn is_temporary(self) -> bool {
        match self {
            PassRefusal::RateLimited | PassRefusal::Unavailable | PassRefusal::Proxy => true,
            PassRefusal::InvalidRequest
            | PassRefusal::Unauthenticated
            | PassRefusal::InvalidInstallation
            | PassRefusal::DeviceBound
            | PassRefusal::ClientUpdateRequired
            | PassRefusal::AnonymousAiUnavailable
            | PassRefusal::UntrustedOrigin
            | PassRefusal::UnsupportedMediaType
            | PassRefusal::NotFound
            | PassRefusal::Unreadable => false,
        }
    }

    // Whether we are to hear of it: the app asked wrongly, or the door failed without a word of its own.
    pub fn is_defect(self) -> bool {
        match self {
            PassRefusal::InvalidRequest
            | PassRefusal::UntrustedOrigin
            | PassRefusal::UnsupportedMediaType
            | PassRefusal::Proxy
            | PassRefusal::Unreadable => true,
            PassRefusal::Unauthenticated
            | PassRefusal::InvalidInstallation
            | PassRefusal::DeviceBound
            | PassRefusal::ClientUpdateRequired
            | PassRefusal::AnonymousAiUnavailable
            | PassRefusal::RateLimited
            | PassRefusal::Unavailable
            | PassRefusal::NotFound => false,
        }
    }
}

// Why the service did not answer a call, a read of one, or a picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallRefusal {
    InvalidRequest,
    ProviderRejected,
    PassMissing,
    PassSignature,
    PassAudience,
    PassMalformed,
    PassExpired,
    FundingRequired,
    DeviceBound,
    CallUnknown,
    Conflict,
    ResultGone,
    PictureGone,
    TooLarge,
    SubjectExhausted,
    FreeMonthExhausted,
    FreeDayExhausted,
    ConcurrencyExhausted,
    RateLimited,
    Busy,
    Paused,
    AccountingUnavailable,
    ProviderUnavailable,
}

impl CallRefusal {
    pub const ALL: [CallRefusal; 23] = [
        CallRefusal::InvalidRequest,
        CallRefusal::ProviderRejected,
        CallRefusal::PassMissing,
        CallRefusal::PassSignature,
        CallRefusal::PassAudience,
        CallRefusal::PassMalformed,
        CallRefusal::PassExpired,
        CallRefusal::FundingRequired,
        CallRefusal::DeviceBound,
        CallRefusal::CallUnknown,
        CallRefusal::Conflict,
        CallRefusal::ResultGone,
        CallRefusal::PictureGone,
        CallRefusal::TooLarge,
        CallRefusal::SubjectExhausted,
        CallRefusal::FreeMonthExhausted,
        CallRefusal::FreeDayExhausted,
        CallRefusal::ConcurrencyExhausted,
        CallRefusal::RateLimited,
        CallRefusal::Busy,
        CallRefusal::Paused,
        CallRefusal::AccountingUnavailable,
        CallRefusal::ProviderUnavailable,
    ];

    pub fn new(code: &str) -> Option<CallRefusal> {
        CallRefusal::ALL.into_iter().find(|refusal| refusal.code() == code)
    }

    pub fn code(self) -> &'static str {
        match self {
            CallRefusal::InvalidRequest => "invalid_request",
            CallRefusal::ProviderRejected => "provider_rejected",
            CallRefusal::PassMissing => "pass_missing",
            CallRefusal::PassSignature => "pass_signature",
            CallRefusal::PassAudience => "pass_audience",
            CallRefusal::PassMalformed => "pass_malformed",
            CallRefusal::PassExpired => "pass_expired",
            CallRefusal::FundingRequired => "funding_required",
            CallRefusal::DeviceBound => "device_bound",
            CallRefusal::CallUnknown => "call_unknown",
            CallRefusal::Conflict => "conflict",
            CallRefusal::ResultGone => "result_gone",
            CallRefusal::PictureGone => "picture_gone",
            CallRefusal::TooLarge => "too_large",
            CallRefusal::SubjectExhausted => "subject_exhausted",
            CallRefusal::FreeMonthExhausted => "free_month_exhausted",
            CallRefusal::FreeDayExhausted => "free_day_exhausted",
            CallRefusal::ConcurrencyExhausted => "concurrency_exhausted",
            CallRefusal::RateLimited => "rate_limited",
            CallRefusal::Busy => "busy",
            CallRefusal::Paused => "paused",
            CallRefusal::AccountingUnavailable => "accounting_unavailable",
            CallRefusal::ProviderUnavailable => "provider_unavailable",
        }
    }

    // The status it comes with. Under another it is not the service's own.
    pub(crate) fn status(self) -> u16 {
        match self {
            CallRefusal::InvalidRequest | CallRefusal::ProviderRejected => 400,
            CallRefusal::PassMissing
            | CallRefusal::PassSignature
            | CallRefusal::PassAudience
            | CallRefusal::PassMalformed
            | CallRefusal::PassExpired => 401,
            CallRefusal::FundingRequired | CallRefusal::DeviceBound => 403,
            CallRefusal::CallUnknown => 404,
            CallRefusal::Conflict => 409,
            CallRefusal::ResultGone | CallRefusal::PictureGone => 410,
            CallRefusal::TooLarge => 413,
            CallRefusal::SubjectExhausted
            | CallRefusal::FreeMonthExhausted
            | CallRefusal::FreeDayExhausted
            | CallRefusal::ConcurrencyExhausted
            | CallRefusal::RateLimited => 429,
            CallRefusal::Busy
            | CallRefusal::Paused
            | CallRefusal::AccountingUnavailable
            | CallRefusal::ProviderUnavailable => 503,
        }
    }

    // Whether an allowance may name it, as what stands before every question and not before one alone.
    pub(crate) fn is_of_an_allowance(self) -> bool {
        match self {
            CallRefusal::DeviceBound
            | CallRefusal::SubjectExhausted
            | CallRefusal::FreeMonthExhausted
            | CallRefusal::FreeDayExhausted
            | CallRefusal::ConcurrencyExhausted => true,
            CallRefusal::InvalidRequest
            | CallRefusal::ProviderRejected
            | CallRefusal::PassMissing
            | CallRefusal::PassSignature
            | CallRefusal::PassAudience
            | CallRefusal::PassMalformed
            | CallRefusal::PassExpired
            | CallRefusal::FundingRequired
            | CallRefusal::CallUnknown
            | CallRefusal::Conflict
            | CallRefusal::ResultGone
            | CallRefusal::PictureGone
            | CallRefusal::TooLarge
            | CallRefusal::RateLimited
            | CallRefusal::Busy
            | CallRefusal::Paused
            | CallRefusal::AccountingUnavailable
            | CallRefusal::ProviderUnavailable => false,
        }
    }

    // What waiting does to it, and whether it says that the app is at fault.
    pub(crate) fn weight(self) -> Weight {
        match self {
            CallRefusal::Busy | CallRefusal::AccountingUnavailable => Weight::Passes {
                may_be_admitted: true,
                outlasts_a_loss: true,
            },
            CallRefusal::RateLimited => Weight::Passes {
                may_be_admitted: false,
                outlasts_a_loss: true,
            },
            CallRefusal::Paused
            | CallRefusal::ConcurrencyExhausted
            | CallRefusal::ProviderUnavailable => Weight::Passes {
                may_be_admitted: false,
                outlasts_a_loss: false,
            },
            CallRefusal::DeviceBound
            | CallRefusal::ResultGone
            | CallRefusal::SubjectExhausted
            | CallRefusal::FreeMonthExhausted
            | CallRefusal::FreeDayExhausted => Weight::Stands,
            CallRefusal::InvalidRequest
            | CallRefusal::ProviderRejected
            | CallRefusal::PassMissing
            | CallRefusal::PassSignature
            | CallRefusal::PassAudience
            | CallRefusal::PassMalformed
            | CallRefusal::PassExpired
            | CallRefusal::FundingRequired
            | CallRefusal::CallUnknown
            | CallRefusal::Conflict
            | CallRefusal::PictureGone
            | CallRefusal::TooLarge => Weight::Defect,
        }
    }

    // Whether an allowance or a shared pool is used up. A pass says what its person had as it was signed, so the next call asks for a new one.
    pub fn is_spent(self) -> bool {
        match self {
            CallRefusal::SubjectExhausted
            | CallRefusal::FreeMonthExhausted
            | CallRefusal::FreeDayExhausted => true,
            CallRefusal::InvalidRequest
            | CallRefusal::ProviderRejected
            | CallRefusal::PassMissing
            | CallRefusal::PassSignature
            | CallRefusal::PassAudience
            | CallRefusal::PassMalformed
            | CallRefusal::PassExpired
            | CallRefusal::FundingRequired
            | CallRefusal::DeviceBound
            | CallRefusal::CallUnknown
            | CallRefusal::Conflict
            | CallRefusal::ResultGone
            | CallRefusal::PictureGone
            | CallRefusal::TooLarge
            | CallRefusal::ConcurrencyExhausted
            | CallRefusal::RateLimited
            | CallRefusal::Busy
            | CallRefusal::Paused
            | CallRefusal::AccountingUnavailable
            | CallRefusal::ProviderUnavailable => false,
        }
    }

    // Whether we are to hear of it, once it has ended the asking.
    pub fn is_defect(self) -> bool {
        self.weight() == Weight::Defect
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Weight {
    // Asked again a little later the service may answer.
    Passes {
        // It may be told of a call that the service did admit.
        may_be_admitted: bool,
        // After a lost answer it is waited out for as long as the answer itself.
        outlasts_a_loss: bool,
    },
    Stands,
    Defect,
}

// Why a call that the service began has no answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallFailure {
    ProviderRejected,
    ProviderUnavailable,
    ProviderFailed,
    AccountingUnavailable,
}

impl CallFailure {
    pub const ALL: [CallFailure; 4] = [
        CallFailure::ProviderRejected,
        CallFailure::ProviderUnavailable,
        CallFailure::ProviderFailed,
        CallFailure::AccountingUnavailable,
    ];

    pub fn new(code: &str) -> Option<CallFailure> {
        CallFailure::ALL.into_iter().find(|failure| failure.code() == code)
    }

    pub fn code(self) -> &'static str {
        match self {
            CallFailure::ProviderRejected => "provider_rejected",
            CallFailure::ProviderUnavailable => "provider_unavailable",
            CallFailure::ProviderFailed => "provider_failed",
            CallFailure::AccountingUnavailable => "accounting_unavailable",
        }
    }

    pub fn is_defect(self) -> bool {
        match self {
            CallFailure::ProviderRejected => true,
            CallFailure::ProviderUnavailable
            | CallFailure::ProviderFailed
            | CallFailure::AccountingUnavailable => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use sync_core::json::Json;

    use super::*;

    // Every refusal and failure of the wire's shared examples has a name here, but for the one that background work alone is told.
    #[test]
    fn the_codes_are_those_of_the_shared_wire() {
        let wire = include_str!("../../../../api-contract/ai/wire/fixtures.json");
        let wire = Json::parse(wire.as_bytes()).unwrap();
        let code = |value: &Json| value.get("code").unwrap().as_str().unwrap().to_owned();

        let refused = wire.get("refusals").unwrap().as_array().unwrap().iter();
        let mut refused: BTreeSet<String> =
            refused.map(|refusal| code(refusal.get("body").unwrap())).collect();
        assert!(refused.remove("background_exhausted"));
        let named = CallRefusal::ALL.map(|refusal| refusal.code().to_owned());
        assert_eq!(refused, BTreeSet::from(named));

        let ended = wire.get("textTerminals").unwrap().as_object().unwrap().members().iter();
        let failed = ended
            .filter(|(_, terminal)| terminal.get("event").unwrap().as_str() == Some("failed"))
            .map(|(_, terminal)| code(terminal.get("data").unwrap()));
        let failed: BTreeSet<String> = failed.collect();
        let named = CallFailure::ALL.map(|failure| failure.code().to_owned());
        let unplayed: Vec<&String> = named.iter().filter(|code| !failed.contains(*code)).collect();
        assert_eq!(unplayed, ["accounting_unavailable"]);
        assert!(failed.iter().all(|code| CallFailure::new(code).is_some()));
    }
}

use device_ai::live::LiveCode;
use device_ai::refusals::{CallRefusal, PassRefusal};
use device_ai::wire::allowance::Allowance;
use device_kit::syncing::awaits::Awaits;

// Why Talk does not listen, one for each sentence that the room has for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TalkRefusal {
    SignedOut,
    Offline,
    UpdateRequired,
    NoWindmillOne,
    NotFunded,
    // Until then, where the service said it.
    AllowanceUsed { returns_at: Option<u64> },
    NotTurnedOn,
    Microphone,
    AnotherRequest,
    Busy,
    Off,
    Defect,
}

impl TalkRefusal {
    pub fn name(self) -> &'static str {
        match self {
            TalkRefusal::SignedOut => "signedOut",
            TalkRefusal::Offline => "offline",
            TalkRefusal::UpdateRequired => "updateRequired",
            TalkRefusal::NoWindmillOne => "noWindmillOne",
            TalkRefusal::NotFunded => "notFunded",
            TalkRefusal::AllowanceUsed { .. } => "allowanceUsed",
            TalkRefusal::NotTurnedOn => "notTurnedOn",
            TalkRefusal::Microphone => "microphone",
            TalkRefusal::AnotherRequest => "anotherRequest",
            TalkRefusal::Busy => "busy",
            TalkRefusal::Off => "off",
            TalkRefusal::Defect => "defect",
        }
    }

    // What the person has does not pay for Talk now, so their next press is asked about before it listens.
    pub fn is_unpaid(self) -> bool {
        match self {
            TalkRefusal::NoWindmillOne
            | TalkRefusal::NotFunded
            | TalkRefusal::AllowanceUsed { .. } => true,
            TalkRefusal::SignedOut
            | TalkRefusal::Offline
            | TalkRefusal::UpdateRequired
            | TalkRefusal::NotTurnedOn
            | TalkRefusal::Microphone
            | TalkRefusal::AnotherRequest
            | TalkRefusal::Busy
            | TalkRefusal::Off
            | TalkRefusal::Defect => false,
        }
    }

    // Of a journal whose pages do not come: what keeps them, and never that the network is gone where the service answered.
    pub fn at_journal(awaits: Awaits, is_connected: bool) -> TalkRefusal {
        match awaits {
            Awaits::SignIn => TalkRefusal::SignedOut,
            Awaits::Update => TalkRefusal::UpdateRequired,
            Awaits::Answers if is_connected => TalkRefusal::Busy,
            Awaits::Answers | Awaits::Network => TalkRefusal::Offline,
        }
    }

    // Of the door that signs the passes.
    pub fn at_pass_door(refusal: PassRefusal) -> TalkRefusal {
        match refusal {
            PassRefusal::ClientUpdateRequired => TalkRefusal::UpdateRequired,
            PassRefusal::Unauthenticated | PassRefusal::InvalidInstallation => {
                TalkRefusal::SignedOut
            }
            PassRefusal::NotFound | PassRefusal::Unavailable => TalkRefusal::Off,
            PassRefusal::RateLimited | PassRefusal::Proxy => TalkRefusal::Busy,
            PassRefusal::InvalidRequest
            | PassRefusal::DeviceBound
            | PassRefusal::AnonymousAiUnavailable
            | PassRefusal::UntrustedOrigin
            | PassRefusal::UnsupportedMediaType
            | PassRefusal::Unreadable => TalkRefusal::Defect,
        }
    }

    pub fn at_live_door(refusal: CallRefusal, allowance: Option<Allowance>) -> TalkRefusal {
        match refusal {
            CallRefusal::FundingRequired => TalkRefusal::NotFunded,
            CallRefusal::SubjectExhausted => TalkRefusal::AllowanceUsed {
                returns_at: allowance.and_then(|allowance| allowance.returns_at()),
            },
            CallRefusal::ConcurrencyExhausted => TalkRefusal::AnotherRequest,
            CallRefusal::Busy | CallRefusal::RateLimited | CallRefusal::AccountingUnavailable => {
                TalkRefusal::Busy
            }
            CallRefusal::ProviderUnavailable | CallRefusal::Paused => TalkRefusal::Off,
            CallRefusal::InvalidRequest
            | CallRefusal::ProviderRejected
            | CallRefusal::PassMissing
            | CallRefusal::PassSignature
            | CallRefusal::PassAudience
            | CallRefusal::PassMalformed
            | CallRefusal::PassExpired
            | CallRefusal::DeviceBound
            | CallRefusal::CallUnknown
            | CallRefusal::Conflict
            | CallRefusal::ResultGone
            | CallRefusal::PictureGone
            | CallRefusal::TooLarge
            | CallRefusal::FreeMonthExhausted
            | CallRefusal::FreeDayExhausted => TalkRefusal::Defect,
        }
    }

    // Of the code that a take ended with. None where that is no refusal, or one that nobody here knows.
    pub fn at_end(code: LiveCode, allowance: Option<Allowance>) -> Option<TalkRefusal> {
        match code {
            LiveCode::Refused(refusal) => Some(TalkRefusal::at_live_door(refusal, allowance)),
            LiveCode::NoPass(refusal) => Some(TalkRefusal::at_pass_door(refusal)),
            LiveCode::Offline => Some(TalkRefusal::Offline),
            LiveCode::Restarting => Some(TalkRefusal::Off),
            LiveCode::ProviderFailed | LiveCode::Unreadable => Some(TalkRefusal::Defect),
            LiveCode::Idle | LiveCode::WentAway | LiveCode::SessionLimit | LiveCode::Unnamed => {
                None
            }
        }
    }
}

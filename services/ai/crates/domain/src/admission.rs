use crate::{
    Attempt, Call, CallerId, Capability, Identity, ModelClass, ModelRoute, NanoUsd, StaticCode,
    Tier, TierRule, codes::labels,
};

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

pub enum AdmissionOutcome {
    Admitted(Call),
    Existing(Call),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AllowancePeriod {
    Lifetime,
    CalendarMonthUtc,
    BillingPeriod,
}

labels!(AllowancePeriod, AllowancePeriod::Lifetime => "lifetime", AllowancePeriod::CalendarMonthUtc => "calendar_month_utc", AllowancePeriod::BillingPeriod => "billing_period");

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

pub fn replay_call(existing: Capability, requested: Capability) -> Result<(), StaticCode> {
    if existing != requested || requested == Capability::Transcription {
        return Err(StaticCode::Conflict);
    }
    Ok(())
}

pub fn admission_gate(
    bound: bool,
    capability: Capability,
    tier: &TierRule,
    in_flight: u64,
) -> Result<(), StaticCode> {
    if bound {
        return Err(StaticCode::DeviceBound);
    }
    if capability == Capability::Transcription && !tier.transcription {
        return Err(StaticCode::FundingRequired);
    }
    if in_flight >= u64::from(tier.in_flight) {
        return Err(StaticCode::ConcurrencyExhausted);
    }
    Ok(())
}

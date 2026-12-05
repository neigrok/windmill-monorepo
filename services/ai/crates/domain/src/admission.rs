use crate::{
    Attempt, BackgroundCeiling, Balance, Budget, Call, CallerId, Capability, GrantsInForce,
    Identity, ModelClass, ModelRoute, NanoUsd, Pin, StaticCode, Tier, TierRule, codes::labels,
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

fn funded(capability: Capability, transcription: bool) -> Result<(), StaticCode> {
    if capability == Capability::Transcription && !transcription {
        return Err(StaticCode::FundingRequired);
    }
    Ok(())
}

impl Allowance {
    pub fn admits(&self, capability: Capability) -> Result<(), StaticCode> {
        funded(capability, self.transcription)?;
        if self.code != StaticCode::Ok {
            return Err(self.code);
        }
        Ok(())
    }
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
    funded(capability, tier.transcription)?;
    if in_flight >= u64::from(tier.in_flight) {
        return Err(StaticCode::ConcurrencyExhausted);
    }
    Ok(())
}

pub struct Scope {
    pub(crate) tier: Tier,
    pub(crate) period: AllowancePeriod,
    pub(crate) rule: TierRule,
    pub(crate) own: Own,
    pub(crate) month: Option<Budget>,
    pub(crate) day: Option<Budget>,
    pub(crate) hour: Option<BackgroundCeiling>,
    pub(crate) in_flight: u64,
    pub(crate) bound: bool,
}

pub(crate) enum Own {
    Budget(Budget),
    Grants(GrantsInForce),
}

impl Own {
    fn balance(&self) -> Result<Balance, StaticCode> {
        match self {
            Self::Budget(budget) => Balance::of(budget),
            Self::Grants(grants) => grants.balance()?.ok_or(StaticCode::AccountingUnavailable),
        }
    }
}

struct Room {
    remaining: NanoUsd,
    refusal: StaticCode,
    resets_at: Option<i64>,
}

impl Room {
    fn of(balance: &Balance) -> Self {
        Self {
            remaining: balance.remaining,
            refusal: balance.kind.refusal(),
            resets_at: balance.resets_at,
        }
    }
}

impl Scope {
    pub fn allowance(&self) -> Result<Allowance, StaticCode> {
        let own = self.own.balance()?;
        let (code, budget_resets_at) =
            match admission_gate(self.bound, Capability::Text, &self.rule, self.in_flight) {
                Err(code) => (code, None),
                Ok(()) => self
                    .rooms(&own)?
                    .into_iter()
                    .find(|room| room.remaining == NanoUsd::ZERO)
                    .map_or((StaticCode::Ok, None), |room| {
                        (room.refusal, room.resets_at)
                    }),
            };
        Ok(Allowance {
            tier: self.tier,
            period: self.period,
            limit: own.limit,
            used: own.spent,
            reserved: own.held,
            remaining: own.remaining,
            resets_at: own.resets_at,
            budget_resets_at,
            code,
            text: self.rule.text,
            transcription: self.rule.transcription,
        })
    }

    fn rooms(&self, own: &Balance) -> Result<Vec<Room>, StaticCode> {
        let mut rooms = vec![Room::of(own)];
        for budget in self.month.iter().chain(&self.day) {
            rooms.push(Room::of(&Balance::of(budget)?));
        }
        if let Some(hour) = &self.hour {
            rooms.push(Room {
                remaining: hour.remaining()?,
                refusal: StaticCode::BackgroundHour,
                resets_at: None,
            });
        }
        Ok(rooms)
    }

    pub(crate) fn limits(&self) -> Result<Vec<(NanoUsd, StaticCode)>, StaticCode> {
        Ok(self
            .rooms(&self.own.balance()?)?
            .into_iter()
            .map(|room| (room.remaining, room.refusal))
            .collect())
    }

    pub(crate) fn pins(&self, reservation: NanoUsd) -> Result<Vec<Pin>, StaticCode> {
        let mut pins = match &self.own {
            Own::Budget(budget) => vec![budget.pin()?],
            Own::Grants(grants) => grants.pins(reservation, NanoUsd::ZERO, None)?,
        };
        for pool in self.month.iter().chain(&self.day) {
            pins.push(pool.pin()?);
        }
        Ok(pins)
    }
}

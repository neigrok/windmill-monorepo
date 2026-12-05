use crate::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FundDecision {
    Fund,
    Replay,
    Record { grant: i64, period: Period },
    Conflict,
}

impl FundDecision {
    pub fn outcome(self) -> GrantOutcome {
        match self {
            Self::Fund => GrantOutcome::Ok,
            Self::Replay => GrantOutcome::Replay,
            Self::Record { .. } => GrantOutcome::Recorded,
            Self::Conflict => GrantOutcome::Conflict,
        }
    }
}

impl Fund {
    pub fn decide(&self, existing: Option<&Grant>) -> Result<FundDecision, StaticCode> {
        if self.plan != Plan::One || self.reference.is_empty() || self.reference.len() > 256 {
            return Err(StaticCode::InvalidRequest);
        }
        Principal::new("account", self.account_id.clone())?;
        Period::new(self.period.start, self.period.end)?;
        let Some(grant) = existing else {
            return Ok(FundDecision::Fund);
        };
        if grant.account_id != self.account_id {
            return Ok(FundDecision::Conflict);
        }
        if grant.requested_start.is_some() {
            return Ok(if grant.period == self.period {
                FundDecision::Replay
            } else {
                FundDecision::Conflict
            });
        }
        if grant.period.end != self.period.end || self.period.start > grant.period.start {
            return Ok(FundDecision::Conflict);
        }
        Ok(FundDecision::Record {
            grant: grant.id,
            period: self.period,
        })
    }
}

impl Grant {
    pub fn close_at(&self, instant: i64) -> Result<i64, StaticCode> {
        if instant < 0 {
            return Err(StaticCode::InvalidRequest);
        }
        Ok(self
            .closed_at
            .map_or(instant, |closed_at| closed_at.min(instant)))
    }
}

#[derive(Clone, Default)]
pub struct GrantsInForce(Vec<Grant>);

impl GrantsInForce {
    pub fn new(grants: Vec<Grant>, now: i64) -> Self {
        let mut grants: Vec<Grant> = grants
            .into_iter()
            .filter(|grant| grant.in_force(now))
            .collect();
        grants.sort_by(|left, right| {
            (left.expiry(), left.period.start, left.reference.as_bytes()).cmp(&(
                right.expiry(),
                right.period.start,
                right.reference.as_bytes(),
            ))
        });
        Self(grants)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn resetting(&self) -> Option<&Grant> {
        self.0
            .iter()
            .find(|grant| grant.source == GrantSource::Subscription)
            .or(self.0.first())
    }

    pub fn draw(&self, reservation: NanoUsd) -> Result<Option<&Grant>, StaticCode> {
        for grant in &self.0 {
            if grant.amount.remaining(grant.spent, grant.held)? >= reservation {
                return Ok(Some(grant));
            }
        }
        Ok(None)
    }

    pub fn balance(&self) -> Result<Option<Balance>, StaticCode> {
        let Some(resetting) = self.resetting() else {
            return Ok(None);
        };
        let mut balance = Balance {
            kind: BudgetKind::Grant,
            limit: NanoUsd::ZERO,
            spent: NanoUsd::ZERO,
            held: NanoUsd::ZERO,
            remaining: NanoUsd::ZERO,
            resets_at: Some(resetting.expiry()),
        };
        for grant in &self.0 {
            balance.limit = balance.limit.checked_add(grant.amount)?;
            balance.spent = balance.spent.checked_add(grant.spent)?;
            balance.held = balance.held.checked_add(grant.held)?;
            balance.remaining = balance
                .remaining
                .checked_add(grant.amount.remaining(grant.spent, grant.held)?)?;
        }
        Ok(Some(balance))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OwnerGrantDecision {
    Existing,
    Fund,
    Cap,
}

pub fn owner_grant(
    active: bool,
    funded_this_month: bool,
    funded_accounts: u64,
    cap: u32,
) -> OwnerGrantDecision {
    if active || funded_this_month {
        return OwnerGrantDecision::Existing;
    }
    if funded_accounts >= u64::from(cap) {
        return OwnerGrantDecision::Cap;
    }
    OwnerGrantDecision::Fund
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Draw {
    pub spent: NanoUsd,
    pub held: NanoUsd,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LegMove {
    pub reserved_before: NanoUsd,
    pub spent: i64,
    pub held: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Legs(Vec<NanoUsd>);

impl Legs {
    pub fn new(reserved_before: Vec<NanoUsd>) -> Result<Self, StaticCode> {
        if reserved_before.first() != Some(&NanoUsd::ZERO)
            || reserved_before.windows(2).any(|pair| pair[0] >= pair[1])
        {
            return Err(StaticCode::InvalidRequest);
        }
        Ok(Self(reserved_before))
    }

    pub fn count(&self) -> u32 {
        u32::try_from(self.0.len()).unwrap_or(u32::MAX)
    }

    pub fn moves(&self, from: Draw, to: Draw) -> Result<Vec<LegMove>, StaticCode> {
        Ok(self
            .0
            .iter()
            .zip(self.split(from)?)
            .zip(self.split(to)?)
            .map(|((reserved_before, from), to)| LegMove {
                reserved_before: *reserved_before,
                spent: to.spent.nanos() - from.spent.nanos(),
                held: to.held.nanos() - from.held.nanos(),
            })
            .collect())
    }

    fn split(&self, draw: Draw) -> Result<Vec<Draw>, StaticCode> {
        let mut left = draw;
        let mut legs = Vec::with_capacity(self.0.len());
        for pair in self.0.windows(2) {
            let reserved = pair[1].checked_sub(pair[0])?;
            let spent = left.spent.min(reserved);
            let held = left.held.min(reserved.checked_sub(spent)?);
            left = Draw {
                spent: left.spent.checked_sub(spent)?,
                held: left.held.checked_sub(held)?,
            };
            legs.push(Draw { spent, held });
        }
        legs.push(left);
        Ok(legs)
    }
}

#[derive(Clone, Debug)]
pub struct MoneyChange {
    pub state: CallState,
    pub cost: NanoUsd,
    pub from: Draw,
    pub to: Draw,
    pub excess: NanoUsd,
    pub usage: Option<TokenUsage>,
    pub audio_bytes: u64,
    pub audio_seconds: u64,
    pub turns: u32,
}

impl Call {
    pub fn settlement(
        &self,
        charge: Charge,
        price: &ModelPrice,
        applied: NanoUsd,
        held: NanoUsd,
    ) -> Result<MoneyChange, StaticCode> {
        if !self.state.is_open()
            || (self.state == CallState::Reserved && !matches!(charge, Charge::Unconsumed))
        {
            return Err(StaticCode::Conflict);
        }
        let mut usage = None;
        let mut audio = (self.audio_bytes, self.audio_seconds, self.turns);
        let (state, cost) = match charge {
            Charge::Usage(counts) => {
                if self.capability != Capability::Text {
                    return Err(StaticCode::InvalidRequest);
                }
                usage = Some(counts);
                (CallState::Settled, price.text_cost(counts)?)
            }
            Charge::Audio {
                bytes,
                seconds,
                turns,
            } => {
                if self.capability != Capability::Transcription {
                    return Err(StaticCode::InvalidRequest);
                }
                validate_audio(bytes, seconds, turns)?;
                if bytes < self.audio_bytes
                    || seconds < self.audio_seconds
                    || turns < self.turns
                    || seconds > u64::from(self.slices) * 60
                {
                    return Err(StaticCode::InvalidRequest);
                }
                audio = (bytes, seconds, turns);
                (CallState::Settled, price.audio_cost(seconds)?)
            }
            Charge::Unconsumed => {
                if applied != NanoUsd::ZERO {
                    return Err(StaticCode::Conflict);
                }
                (CallState::Unconsumed, NanoUsd::ZERO)
            }
            Charge::Assumed => (CallState::Assumed, self.reservation),
        };
        Ok(MoneyChange {
            state,
            cost,
            from: Draw {
                spent: applied,
                held,
            },
            to: Draw {
                spent: cost,
                held: NanoUsd::ZERO,
            },
            excess: NanoUsd::new(cost.nanos().saturating_sub(self.reservation.nanos()).max(0))?,
            usage,
            audio_bytes: audio.0,
            audio_seconds: audio.1,
            turns: audio.2,
        })
    }

    pub fn correction(&self, cost: NanoUsd) -> Result<i64, StaticCode> {
        if self.state != CallState::Assumed {
            return Err(StaticCode::Conflict);
        }
        cost.nanos()
            .checked_sub(
                self.charged
                    .ok_or(StaticCode::AccountingUnavailable)?
                    .nanos(),
            )
            .ok_or(StaticCode::InvalidRequest)
    }
}

#[derive(Clone, Debug)]
pub struct LiveSlice {
    pub reservation: NanoUsd,
    pub from: Draw,
    pub to: Draw,
    pub budget_id: i64,
}

pub struct LiveCapacity {
    pub applied: NanoUsd,
    pub held: NanoUsd,
    pub grants: GrantsInForce,
    pub fuse_open: bool,
}

impl LiveProgress {
    pub fn is_replay(&self, call: &Call) -> bool {
        self.slice == call.slices
            && self.audio_bytes == call.audio_bytes
            && self.audio_seconds == call.audio_seconds
            && self.turns == call.turns
    }

    pub fn reserve(
        &self,
        call: &Call,
        price: &ModelPrice,
        capacity: LiveCapacity,
    ) -> Result<LiveSlice, StaticCode> {
        validate_audio(self.audio_bytes, self.audio_seconds, self.turns)?;
        if call.capability != Capability::Transcription || call.state != CallState::Dispatched {
            return Err(StaticCode::Conflict);
        }
        if self.slice
            != call
                .slices
                .checked_add(1)
                .ok_or(StaticCode::InvalidRequest)?
            || self.audio_bytes < call.audio_bytes
            || self.audio_seconds < call.audio_seconds
            || self.turns < call.turns
            || self.audio_seconds > u64::from(call.slices) * 60
        {
            return Err(StaticCode::InvalidRequest);
        }
        if capacity.grants.is_empty() {
            return Err(StaticCode::FundingRequired);
        }
        if capacity.fuse_open {
            return Err(StaticCode::Paused);
        }
        let reservation = price.audio_rate()?.checked_mul(u64::from(self.slice))?;
        let grant = capacity
            .grants
            .draw(reservation.checked_sub(call.reservation)?)?
            .ok_or(StaticCode::SubjectExhausted)?;
        let cost = price.audio_cost(self.audio_seconds)?;
        if cost < capacity.applied {
            return Err(StaticCode::InvalidRequest);
        }
        Ok(LiveSlice {
            reservation,
            from: Draw {
                spent: capacity.applied,
                held: capacity.held,
            },
            to: Draw {
                spent: cost,
                held: reservation.checked_sub(cost)?,
            },
            budget_id: grant.budget_id,
        })
    }
}

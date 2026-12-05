use crate::{
    CallerId, Client, Draw, LIVE_SLICE, Legs, ModelClass, ModelPrice, NanoUsd, Principal, Provider,
    StaticCode, Tier, codes::labels, validate_audio,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Capability {
    Text,
    Transcription,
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

labels!(Capability, Capability::Text => "text", Capability::Transcription => "transcription");
labels!(CallState, CallState::Reserved => "reserved", CallState::Dispatched => "dispatched", CallState::Settled => "settled", CallState::Unconsumed => "unconsumed", CallState::Assumed => "assumed");
labels!(Stop, Stop::Completed => "completed", Stop::ToolCalls => "tool_calls", Stop::Truncated => "truncated", Stop::Declined => "declined", Stop::Cut => "cut");

impl CallState {
    pub fn is_open(self) -> bool {
        matches!(self, Self::Reserved | Self::Dispatched)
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

impl From<Charge> for Settlement {
    fn from(charge: Charge) -> Self {
        Self {
            charge,
            stop: None,
            code: None,
            provider_request_id: None,
        }
    }
}

impl Settlement {
    pub fn withdrawn() -> Self {
        Self {
            code: Some(StaticCode::AccountingUnavailable),
            ..Charge::Unconsumed.into()
        }
    }

    pub fn orphaned(call: &Call) -> Self {
        let charge = if call.state == CallState::Reserved {
            Charge::Unconsumed
        } else {
            Charge::Assumed
        };
        Self {
            code: Some(StaticCode::ProviderFailed),
            ..charge.into()
        }
    }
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
pub struct CallEnd {
    pub state: CallState,
    pub cost: NanoUsd,
    pub from: Draw,
    pub to: Draw,
    pub excess: NanoUsd,
    pub replay: bool,
    pub usage: Option<TokenUsage>,
    pub audio_bytes: u64,
    pub audio_seconds: u64,
    pub turns: u32,
    pub provider_request_id: Option<String>,
    pub stop: Option<Stop>,
    pub code: Option<StaticCode>,
}

impl CallEnd {
    pub fn outcome(&self, legs: &Legs) -> SettlementOutcome {
        SettlementOutcome {
            state: self.state,
            charged: self.cost,
            excess: self.excess,
            replay: self.replay,
            legs: legs.count(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Correction {
    Replay(NanoUsd),
    Change {
        from: Draw,
        to: Draw,
        at: i64,
        excess: NanoUsd,
    },
}

impl Correction {
    pub fn outcome(&self, legs: &Legs) -> SettlementOutcome {
        let (charged, excess, replay) = match *self {
            Self::Replay(cost) => (cost, NanoUsd::ZERO, true),
            Self::Change { to, excess, .. } => (to.spent, excess, false),
        };
        SettlementOutcome {
            state: CallState::Assumed,
            charged,
            excess,
            replay,
            legs: legs.count(),
        }
    }
}

impl Call {
    pub fn reserved_seconds(&self) -> u64 {
        u64::from(self.slices) * LIVE_SLICE
    }

    pub fn grant_account(&self) -> Option<&str> {
        match (&self.principal, self.tier) {
            (Principal::Account(account), Tier::One) => Some(account),
            _ => None,
        }
    }

    fn excess(&self, cost: NanoUsd) -> Result<NanoUsd, StaticCode> {
        NanoUsd::new(cost.nanos().saturating_sub(self.reservation.nanos()).max(0))
    }

    pub fn replay(&self, settlement: &Settlement) -> Result<Option<CallEnd>, StaticCode> {
        if !self.state.is_open() {
            let cost = self.charged.ok_or(StaticCode::AccountingUnavailable)?;
            let recorded = Draw {
                spent: cost,
                held: NanoUsd::ZERO,
            };
            return Ok(Some(CallEnd {
                state: self.state,
                cost,
                from: recorded,
                to: recorded,
                excess: NanoUsd::ZERO,
                replay: true,
                usage: self.usage,
                audio_bytes: self.audio_bytes,
                audio_seconds: self.audio_seconds,
                turns: self.turns,
                provider_request_id: self.provider_request_id.clone(),
                stop: self.stop,
                code: self.code,
            }));
        }
        if self.state == CallState::Reserved && !matches!(settlement.charge, Charge::Unconsumed) {
            return Err(StaticCode::Conflict);
        }
        if let Some(id) = &settlement.provider_request_id
            && (id.len() > 256
                || !id
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.' | b':')))
        {
            return Err(StaticCode::InvalidRequest);
        }
        Ok(None)
    }

    pub fn settlement(
        &self,
        settlement: impl Into<Settlement>,
        price: &ModelPrice,
        applied: NanoUsd,
        held: NanoUsd,
    ) -> Result<CallEnd, StaticCode> {
        let settlement = settlement.into();
        if let Some(end) = self.replay(&settlement)? {
            return Ok(end);
        }
        let mut usage = None;
        let mut audio = (self.audio_bytes, self.audio_seconds, self.turns);
        let (state, cost) = match settlement.charge {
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
                    || seconds > self.reserved_seconds()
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
        Ok(CallEnd {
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
            excess: self.excess(cost)?,
            replay: false,
            usage,
            audio_bytes: audio.0,
            audio_seconds: audio.1,
            turns: audio.2,
            provider_request_id: settlement.provider_request_id,
            stop: settlement.stop,
            code: settlement.code,
        })
    }

    pub fn correction(&self, cost: NanoUsd) -> Result<Correction, StaticCode> {
        if self.state != CallState::Assumed {
            return Err(StaticCode::Conflict);
        }
        let charged = self.charged.ok_or(StaticCode::AccountingUnavailable)?;
        let delta = cost
            .nanos()
            .checked_sub(charged.nanos())
            .ok_or(StaticCode::InvalidRequest)?;
        if delta == 0 && self.original_charge.is_some() {
            return Ok(Correction::Replay(cost));
        }
        Ok(Correction::Change {
            from: Draw {
                spent: charged,
                held: NanoUsd::ZERO,
            },
            to: Draw {
                spent: cost,
                held: NanoUsd::ZERO,
            },
            at: self.ended_at.ok_or(StaticCode::AccountingUnavailable)?,
            excess: self.excess(cost)?,
        })
    }
}

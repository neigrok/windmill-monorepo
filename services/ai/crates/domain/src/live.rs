use crate::{Call, CallState, Capability, Draw, GrantsInForce, ModelPrice, NanoUsd, StaticCode};

pub const LIVE_SLICE: u64 = 60;
pub const AUDIO_BYTES_PER_SECOND: u64 = 48_000;

pub fn turn_seconds(bytes: u64) -> u64 {
    bytes.div_ceil(AUDIO_BYTES_PER_SECOND)
}

pub fn rounded_audio_seconds(turn_bytes: &[u64]) -> Result<u64, StaticCode> {
    turn_bytes.iter().try_fold(0_u64, |total, bytes| {
        if bytes % 2 != 0 || *bytes > u64::MAX - (AUDIO_BYTES_PER_SECOND - 1) {
            return Err(StaticCode::InvalidRequest);
        }
        total
            .checked_add(turn_seconds(*bytes))
            .ok_or(StaticCode::InvalidRequest)
    })
}

pub fn validate_audio(bytes: u64, seconds: u64, turns: u32) -> Result<(), StaticCode> {
    if bytes == 0 {
        if seconds == 0 && turns == 0 {
            return Ok(());
        }
        return Err(StaticCode::InvalidRequest);
    }
    let minimum = rounded_audio_seconds(&[bytes])?;
    let maximum = minimum
        .checked_add(u64::from(turns.saturating_sub(1)))
        .ok_or(StaticCode::InvalidRequest)?;
    if turns == 0 || seconds < minimum || seconds > maximum || u64::from(turns) > seconds {
        return Err(StaticCode::InvalidRequest);
    }
    Ok(())
}

#[derive(Clone, Debug)]
pub struct LiveProgress {
    pub slice: u32,
    pub audio_bytes: u64,
    pub audio_seconds: u64,
    pub turns: u32,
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
    pub fn replays(&self, call: &Call) -> Result<bool, StaticCode> {
        if call.state != CallState::Dispatched || call.capability != Capability::Transcription {
            return Err(StaticCode::Conflict);
        }
        Ok(self.is_replay(call))
    }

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
            || self.audio_seconds > call.reserved_seconds()
        {
            return Err(StaticCode::InvalidRequest);
        }
        if capacity.grants.is_empty() {
            return Err(StaticCode::FundingRequired);
        }
        if capacity.fuse_open {
            return Err(StaticCode::Paused);
        }
        let reservation = price.reserve_audio(self.slice)?;
        let grant = capacity
            .grants
            .grant_for(reservation.checked_sub(call.reservation)?)?;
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

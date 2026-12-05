use crate::{Call, CallState, Capability, Draw, GrantsInForce, ModelPrice, NanoUsd, StaticCode};

pub fn rounded_audio_seconds(turn_bytes: &[u64]) -> Result<u64, StaticCode> {
    turn_bytes.iter().try_fold(0_u64, |total, bytes| {
        if bytes % 2 != 0 {
            return Err(StaticCode::InvalidRequest);
        }
        let seconds = bytes
            .checked_add(47_999)
            .ok_or(StaticCode::InvalidRequest)?
            / 48_000;
        total.checked_add(seconds).ok_or(StaticCode::InvalidRequest)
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

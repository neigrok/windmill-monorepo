use sync_core::clock::{EpochMs, Hlc};
use sync_core::errors::StampError;
use sync_core::stamp::Actor;

pub trait Clock: Send + Sync {
    fn now(&self) -> EpochMs;
}

pub trait Entropy: Send + Sync {
    fn fill(&self, bytes: &mut [u8]);
}

// The greatest ms of any stored server stamp, which a restarted engine's clock starts above.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClockFloor(u64);

impl ClockFloor {
    pub fn new(ms: u64) -> Self {
        Self(ms)
    }

    pub fn ms(self) -> u64 {
        self.0
    }

    // The engine's clock at `(floor + 1, 0)`, so no restart reissues a stored `(ms, n):srv`.
    pub fn clock(self) -> Result<Hlc, StampError> {
        Hlc::new(self.0.saturating_add(1), 0, Actor::SERVER)
    }
}

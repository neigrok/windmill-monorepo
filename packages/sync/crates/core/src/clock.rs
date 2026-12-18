use std::time::Duration;

use crate::errors::StampError;
use crate::json::Json;
use crate::limits::MAX_SKEW;
use crate::number::Number;
use crate::stamp::{Actor, ServerStamp, Stamp};

// A wall-clock time in milliseconds since the Unix epoch: a safe integer from zero on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EpochMs(u64);

impl EpochMs {
    pub const ZERO: Self = Self(0);
    pub const LAST: Self = Self(Number::MAX_SAFE_COUNT);

    pub fn new(ms: u64) -> Option<Self> {
        if ms > Number::MAX_SAFE_COUNT {
            return None;
        }

        Some(Self(ms))
    }

    pub fn parse(value: &Json) -> Option<Self> {
        value.as_number().and_then(Number::safe_count).map(Self)
    }

    pub fn get(self) -> u64 {
        self.0
    }

    // This time once `elapsed` has passed, no later than the last one an EpochMs holds.
    pub fn after(self, elapsed: Duration) -> Self {
        let elapsed = u64::try_from(elapsed.as_millis()).unwrap_or(Number::MAX_SAFE_COUNT);
        Self(self.0.saturating_add(elapsed).min(Number::MAX_SAFE_COUNT))
    }

    // This time less `elapsed`, none where that is before the epoch.
    pub fn before(self, elapsed: Duration) -> Option<Self> {
        let elapsed = u64::try_from(elapsed.as_millis()).ok()?;
        self.0.checked_sub(elapsed).map(Self)
    }
}

// How far past the server's now a client's stamp or time may read (§6.1 step 2, §10.4).
#[derive(Clone, Copy, Debug)]
pub struct SkewBound {
    server_now: EpochMs,
    last_ms: u64,
}

impl SkewBound {
    pub fn new(server_now: EpochMs) -> Self {
        let skew = u64::try_from(MAX_SKEW.as_millis()).unwrap_or(u64::MAX);
        Self {
            server_now,
            last_ms: server_now.get().saturating_add(skew),
        }
    }

    pub fn is_past(&self, ms: u64) -> bool {
        ms > self.last_ms
    }

    // What a time past the bound is stored as, the server's now, and none for one within it.
    pub fn clamped(&self, time: &Json) -> Option<Json> {
        let is_late = EpochMs::parse(time).is_some_and(|at| self.is_past(at.get()));
        is_late.then(|| Json::Number(Number::count(self.server_now.get())))
    }
}

// The hybrid logical clock: the last stamp it issued or observed, under its own actor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hlc {
    last: Stamp,
}

impl Hlc {
    pub fn new(ms: u64, counter: u32, actor: Actor) -> Result<Self, StampError> {
        let last = Stamp::new(ms, counter, actor)?;

        Ok(Self { last })
    }

    pub fn ms(&self) -> u64 {
        self.last.ms()
    }

    pub fn counter(&self) -> u32 {
        self.last.counter()
    }

    pub fn actor(&self) -> &Actor {
        self.last.actor()
    }

    // The next stamp: the physical time if it is ahead, else one counter on, else the next ms.
    pub fn tick(&mut self, phys_now: u64) -> Result<Stamp, StampError> {
        let ms = self.last.ms();
        let counter = self.last.counter();
        let actor = *self.last.actor();

        if phys_now > ms {
            let next = Stamp::new(phys_now, 0, actor)
                .map_err(|_| StampError::PhysicalTimeBeyondSafe { phys_now })?;
            self.last = next;
            return Ok(next);
        }

        let next = match counter.checked_add(1) {
            Some(next_counter) => Stamp::new(ms, next_counter, actor),
            None => Stamp::new(ms + 1, 0, actor),
        };
        let next = next.map_err(|_| StampError::ClockExhausted { ms, counter })?;
        self.last = next;
        Ok(next)
    }

    pub fn observe(&mut self, stamp: &Stamp) {
        let observed = stamp.with_actor(*self.last.actor());
        self.last = self.last.max(observed);
    }
}

// The server's one clock (R-10): an Hlc under the server's actor, so each stamp it ticks is a server stamp.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServerClock {
    hlc: Hlc,
}

impl ServerClock {
    pub fn new(ms: u64, counter: u32) -> Result<Self, StampError> {
        let hlc = Hlc::new(ms, counter, Actor::SERVER)?;

        Ok(Self { hlc })
    }

    pub fn ms(&self) -> u64 {
        self.hlc.ms()
    }

    pub fn counter(&self) -> u32 {
        self.hlc.counter()
    }

    pub fn tick(&mut self, phys_now: EpochMs) -> Result<ServerStamp, StampError> {
        let stamp = self.hlc.tick(phys_now.get())?;
        let Some(stamp) = ServerStamp::new(stamp) else {
            unreachable!("the server clock ticks under the server's actor");
        };

        Ok(stamp)
    }

    pub fn observe(&mut self, stamp: &Stamp) {
        self.hlc.observe(stamp);
    }
}

#[cfg(test)]
mod tests {
    use proptest::collection::vec;
    use proptest::prelude::*;
    use proptest::test_runner::TestRunner;

    use super::*;

    #[test]
    fn every_tick_stamps_above_every_earlier_tick_and_observed_stamp() {
        let mut runner = TestRunner::deterministic();
        let operations = vec((any::<bool>(), 0..5_000_u64, any::<u32>()), 1..40);

        let outcome = runner.run(&operations, |operations| {
            let mut clock = Hlc::new(1_000, 0, Actor::new("r_aaaaaaaaaaaa").unwrap()).unwrap();
            let observer = Actor::new("srv").unwrap();
            let mut highest = Stamp::UNSET;

            for (ticks, ms, counter) in operations {
                if ticks {
                    let stamp = clock.tick(ms).unwrap();
                    prop_assert!(stamp > highest, "{stamp} follows {highest}");
                    highest = stamp;
                    continue;
                }

                let seen = Stamp::new(ms, counter, observer).unwrap();
                clock.observe(&seen);
                highest = highest.max(seen);
            }
            Ok(())
        });

        outcome.unwrap();
    }

    #[test]
    fn a_time_past_the_skew_bound_is_stored_as_the_servers_now() {
        let bound = SkewBound::new(EpochMs::new(1_000_000).unwrap());

        let clamped = [b"1300000".as_slice(), b"1300001", b"\"soon\""]
            .map(|time| bound.clamped(&Json::parse(time).unwrap()));

        assert_eq!(
            clamped,
            [None, Some(Json::parse(b"1000000").unwrap()), None]
        );
    }

    #[test]
    fn a_tick_takes_the_physical_time_ahead_else_the_next_counter_else_the_next_ms() {
        let actor = Actor::new("r_aaaaaaaaaaaa").unwrap();
        let mut clock = Hlc::new(1_000, 7, actor).unwrap();
        let mut full = Hlc::new(1_000, u32::MAX, actor).unwrap();

        let stamps = [
            clock.tick(1_000).unwrap(),
            clock.tick(2_000).unwrap(),
            clock.tick(1_500).unwrap(),
            full.tick(1_000).unwrap(),
        ];

        assert_eq!(
            stamps,
            [
                Stamp::new(1_000, 8, actor).unwrap(),
                Stamp::new(2_000, 0, actor).unwrap(),
                Stamp::new(2_000, 1, actor).unwrap(),
                Stamp::new(1_001, 0, actor).unwrap(),
            ]
        );
        assert_eq!([clock.ms(), full.ms()], [2_000, 1_001]);
        assert_eq!([clock.counter(), full.counter()], [1, 0]);
    }

    #[test]
    fn the_server_clock_ticks_past_a_stamp_it_observed_under_its_own_actor() {
        let mut clock = ServerClock::new(1_000, 0).unwrap();

        clock.observe(&Stamp::new(5_000, 3, Actor::new("r_aaaaaaaaaaaa").unwrap()).unwrap());
        let stamp = clock.tick(EpochMs::new(2_000).unwrap()).unwrap();

        assert_eq!(*stamp.stamp(), Stamp::new(5_000, 4, Actor::SERVER).unwrap());
        assert_eq!([clock.ms(), u64::from(clock.counter())], [5_000, 4]);
    }

    #[test]
    fn a_clock_refuses_a_tick_past_two_to_the_fifty_three_naming_the_clock_or_the_time() {
        let actor = Actor::new("srv").unwrap();
        let mut exhausted = Hlc::new(9_007_199_254_740_991, u32::MAX, actor).unwrap();
        let mut fresh = Hlc::new(0, 0, actor).unwrap();

        let refusals = [exhausted.tick(0), fresh.tick(9_007_199_254_740_992)];

        assert_eq!(
            refusals,
            [
                Err(StampError::ClockExhausted {
                    ms: 9_007_199_254_740_991,
                    counter: u32::MAX,
                }),
                Err(StampError::PhysicalTimeBeyondSafe {
                    phys_now: 9_007_199_254_740_992,
                }),
            ]
        );
        assert_eq!(
            exhausted,
            Hlc::new(9_007_199_254_740_991, u32::MAX, actor).unwrap()
        );
        assert_eq!(fresh, Hlc::new(0, 0, actor).unwrap());
    }
}

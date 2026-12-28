use std::time::Duration;

use sync_core::json::{Json, ObjectBuilder};
use sync_core::limits::{BACKOFF_BASE, BACKOFF_CEILING, BACKOFF_LIVE_CEILING};

// The wait between two requests of one kind, on the monotonic clock: a backoff that grows with each failure, and the wait its server asked for, which no request and no kick passes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RequestWait {
    failures: u32,
    until: u64,
    floor: u64,
    after_skew: bool,
    // How many lone entries the server would not take in a row, since it last took a push.
    lone_refusals: u32,
}

impl RequestWait {
    // How many random bytes one backoff takes.
    pub const DRAWS: usize = 8;

    // The instant the next request goes at.
    pub fn until(&self) -> u64 {
        self.until
    }

    // One more failure: a sleep drawn below a bound that doubles with each, up to a ceiling that is lower while a live channel may tell of the server.
    pub fn backoff(self, mono: u64, live: bool, drawn: [u8; Self::DRAWS]) -> Self {
        let ceiling = match live {
            true => BACKOFF_LIVE_CEILING,
            false => BACKOFF_CEILING,
        };
        let slept = Self::sleep(self.failures, ceiling, drawn);

        Self {
            failures: self.failures.saturating_add(1),
            until: self.floor.max(mono.saturating_add(slept)),
            after_skew: false,
            ..self
        }
    }

    // How long a sleep is after so many failures, drawn below a bound that doubles with each up to a ceiling.
    pub(crate) fn sleep(failures: u32, ceiling: Duration, drawn: [u8; Self::DRAWS]) -> u64 {
        let doubled = BACKOFF_BASE.saturating_mul(2_u32.saturating_pow(failures));
        let bound = doubled.min(ceiling).as_millis();
        let slept = (u128::from(u64::from_be_bytes(drawn)) * bound) >> u64::BITS;
        u64::try_from(slept).unwrap_or(u64::MAX)
    }

    // The server would not take one entry alone, and it may be the server that is at fault: the next push waits as if it had asked for that, longer with each in a row, so that it cannot empty a queue as fast as it answers. A live channel tells that it is there, not that it is mended, and shortens nothing.
    pub fn refused_alone(self, mono: u64, drawn: [u8; Self::DRAWS]) -> Self {
        let slept = Self::sleep(self.lone_refusals, BACKOFF_CEILING, drawn);
        Self {
            lone_refusals: self.lone_refusals.saturating_add(1),
            ..self.asked(mono, slept)
        }
    }

    // The server took a push, whatever it says of the entries in it.
    pub fn taken(self) -> Self {
        Self {
            lone_refusals: 0,
            ..self
        }
    }

    // The instant the server asked not to be asked before.
    pub fn floor(&self) -> u64 {
        self.floor
    }

    // How much of what the server asked for is left.
    pub fn asked_left(&self, mono: u64) -> u64 {
        self.floor.saturating_sub(mono)
    }

    // The backoff that follows a recovery from a skewed clock, which no kick cuts short.
    pub fn after_skew(self) -> Self {
        Self {
            after_skew: true,
            ..self
        }
    }

    // The server asked for no push for so long.
    pub fn asked(self, mono: u64, retry_after_ms: u64) -> Self {
        let floor = mono.saturating_add(retry_after_ms);
        Self {
            floor,
            until: self.until.max(floor),
            ..self
        }
    }

    // The server answered what it was asked: what failed before counts no longer, and it is asked again as soon as it allows.
    pub fn answered(self, mono: u64) -> Self {
        Self {
            failures: 0,
            until: mono.max(self.floor),
            after_skew: false,
            ..self
        }
    }

    // Something is there to send, or may be sent again: the sender wakes, no earlier than its server asked.
    pub fn kicked(self, mono: u64) -> Self {
        if self.after_skew && mono < self.until {
            return self;
        }

        Self {
            failures: 0,
            until: mono.max(self.floor),
            after_skew: false,
            ..self
        }
    }

    pub(crate) fn to_json(self) -> Json {
        let wait = ObjectBuilder::new()
            .bool("afterSkew", self.after_skew)
            .count("failures", u64::from(self.failures))
            .count("floor", self.floor)
            .count("until", self.until);
        match self.lone_refusals {
            0 => wait.object(),
            refusals => wait.count("loneRefusals", u64::from(refusals)).object(),
        }
    }

    pub(crate) fn decode(wait: &Json) -> Option<Self> {
        let count = |member: &str| wait.get(member)?.as_number()?.safe_count();
        let lone_refusals = match wait.get("loneRefusals") {
            Some(refusals) => u32::try_from(refusals.as_number()?.safe_count()?).ok()?,
            None => 0,
        };
        Some(Self {
            failures: u32::try_from(count("failures")?).ok()?,
            until: count("until")?,
            floor: count("floor")?,
            lone_refusals,
            after_skew: *wait.get("afterSkew")? == Json::Bool(true),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The first byte drawn is how far into its bound a sleep goes, in parts of 256.
    fn drawn(part: u8) -> [u8; RequestWait::DRAWS] {
        [part, 0, 0, 0, 0, 0, 0, 0]
    }

    #[test]
    fn a_sleep_is_drawn_below_a_bound_that_doubles_up_to_a_ceiling_a_live_channel_lowers() {
        let slept = |live: bool| {
            let mut wait = RequestWait::default();
            let slept = (0..10).map(|_| {
                wait = wait.backoff(0, live, drawn(128));
                wait.until()
            });
            slept.collect::<Vec<u64>>()
        };

        assert_eq!(
            slept(false),
            [
                500, 1000, 2000, 4000, 8000, 16_000, 32_000, 64_000, 128_000, 150_000
            ]
        );
        assert_eq!(
            slept(true),
            [
                500, 1000, 2000, 4000, 8000, 15_000, 15_000, 15_000, 15_000, 15_000
            ]
        );
        assert_eq!(
            RequestWait::default().backoff(70, false, drawn(0)).until(),
            70
        );
    }

    #[test]
    fn a_kick_cuts_a_sleep_short_but_neither_what_a_server_asked_nor_the_sleep_after_a_skewed_clock()
     {
        let asleep = RequestWait::default().backoff(0, false, drawn(255));
        assert_eq!(asleep.kicked(10).until(), 10);
        assert_eq!(
            asleep.kicked(10).backoff(10, false, drawn(128)).until(),
            510
        );

        let asked = asleep.asked(0, 5000);
        assert_eq!(asked.kicked(10).until(), 5000);
        assert_eq!(asked.answered(20).until(), 5000);
        assert_eq!(asked.asked(100, 1000).until(), 5000);
        assert_eq!(asked.kicked(6000).until(), 6000);

        let skewed = asleep.after_skew();
        assert_eq!(skewed.kicked(10), skewed);
        assert_eq!(skewed.kicked(2000).until(), 2000);
    }

    #[test]
    fn each_lone_entry_refused_in_a_row_waits_longer_past_every_kick_until_a_push_is_taken() {
        let refused = |wait: RequestWait| {
            let after = wait.refused_alone(wait.until(), drawn(128));
            assert_eq!(after.kicked(wait.until()).until(), after.until());
            assert_eq!(after.asked_left(wait.until()), after.until() - wait.until());
            (after.kicked(after.until()), after.until() - wait.until())
        };

        let mut wait = RequestWait::default();
        let mut waited = Vec::new();
        for _ in 0..11 {
            let (after, slept) = refused(wait);
            wait = after;
            waited.push(slept);
        }
        assert_eq!(
            waited,
            [
                500, 1000, 2000, 4000, 8000, 16_000, 32_000, 64_000, 128_000, 150_000, 150_000
            ]
        );
        assert_eq!(refused(wait.answered(wait.until())).1, 150_000);
        assert_eq!(refused(wait.taken()).1, 500);
    }
}

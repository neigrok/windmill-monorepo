use std::time::{SystemTime, UNIX_EPOCH};

use rustix::time::{ClockId, clock_gettime};
use sync_replica::clock::ClockReading;

// When it is, for one who writes more than once and stamps each write as it is made.
pub trait Clock: Send + Sync {
    fn now(&self) -> ClockReading;
}

// The phone's two clocks: the one a person may set, and the one that goes on while the phone sleeps and begins anew with each of its starts.
#[derive(Clone, Debug)]
pub struct PhoneClock {
    boot: String,
}

impl PhoneClock {
    // The clock that counts sleep. A Mac's monotonic clock does.
    #[cfg(any(target_os = "android", target_os = "linux"))]
    const AWAKE_OR_NOT: ClockId = ClockId::Boottime;
    #[cfg(not(any(target_os = "android", target_os = "linux")))]
    const AWAKE_OR_NOT: ClockId = ClockId::Monotonic;

    pub fn new(boot: &str) -> PhoneClock {
        PhoneClock {
            boot: boot.to_owned(),
        }
    }

    pub fn now(&self) -> ClockReading {
        // A phone set to a day before 1970 is read as standing at its beginning.
        let wall = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        let wall = u64::try_from(wall.as_millis()).unwrap_or(u64::MAX);

        let since_boot = clock_gettime(PhoneClock::AWAKE_OR_NOT);
        let seconds = u64::try_from(since_boot.tv_sec).unwrap_or_default();
        let nanos = u64::try_from(since_boot.tv_nsec).unwrap_or_default();

        ClockReading::new(wall, seconds * 1000 + nanos / 1_000_000, &self.boot)
    }
}

impl Clock for PhoneClock {
    fn now(&self) -> ClockReading {
        PhoneClock::now(self)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn a_reading_is_in_milliseconds_and_of_the_boot_it_was_taken_in() {
        let since_boot = || {
            let now = clock_gettime(PhoneClock::AWAKE_OR_NOT);
            Duration::try_from(now).unwrap().as_millis() as u64
        };
        let wall = || UNIX_EPOCH.elapsed().unwrap().as_millis() as u64;

        let before = ClockReading::new(wall(), since_boot(), "first boot");
        let reading = PhoneClock::new("first boot").now();
        let after = ClockReading::new(wall(), since_boot(), "first boot");

        let [before, reading, after] = [before, reading, after].map(|reading| {
            let reading = reading.to_json();
            let count = |member| reading.get(member).unwrap().as_number().unwrap().safe_count();
            assert_eq!(reading.get("boot").unwrap().as_str(), Some("first boot"));
            (count("wall").unwrap(), count("mono").unwrap())
        });
        assert!((before.0..=after.0).contains(&reading.0));
        assert!((before.1..=after.1).contains(&reading.1));
    }
}

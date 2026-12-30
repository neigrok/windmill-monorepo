use device_kit::day::EpochMillis;
use sync_replica::clock::ClockReading;

// A take's clock: the phone's wall clock at its press, run on by the clock that counts sleep. A person who sets the phone back cannot make a take longer, and one who sets it on ends it inside its day.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TakeClock {
    wall: u64,
    mono: u64,
}

impl TakeClock {
    pub fn new(pressed: &ClockReading) -> TakeClock {
        TakeClock {
            wall: pressed.wall(),
            mono: pressed.mono(),
        }
    }

    // Moves on to the wall clock where that is later by now.
    pub fn read(&mut self, now: &ClockReading) -> EpochMillis {
        let run_on = self.wall.saturating_add(now.mono().saturating_sub(self.mono));

        *self = TakeClock {
            wall: run_on.max(now.wall()),
            mono: now.mono(),
        };
        EpochMillis::new(i64::try_from(self.wall).unwrap_or(i64::MAX))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_take_s_clock_never_goes_back_and_follows_the_phone_s_where_that_goes_on() {
        let reading = |wall: u64, mono: u64| ClockReading::new(wall, mono, "first boot");
        let mut clock = TakeClock::new(&reading(10_000, 500));

        let read = [
            clock.read(&reading(11_000, 1_500)),
            // Set back, and a second later set on by an hour.
            clock.read(&reading(0, 2_500)),
            clock.read(&reading(3_600_000, 3_500)),
            clock.read(&reading(5_000, 4_500)),
        ];

        let read = read.map(EpochMillis::millis);
        assert_eq!(read, [11_000, 12_000, 3_600_000, 3_601_000]);
    }
}

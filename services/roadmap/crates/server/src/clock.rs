use std::time::{Duration, SystemTime, UNIX_EPOCH};

use sync_core::clock::EpochMs;
use sync_server::ports::clock::Clock;

// The host's time in ms since the Unix epoch; a host set before 1970 reads as the epoch itself.
pub struct WallClock;

impl Clock for WallClock {
    fn now(&self) -> EpochMs {
        let since_epoch = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or(Duration::ZERO);

        EpochMs::ZERO.after(since_epoch)
    }
}

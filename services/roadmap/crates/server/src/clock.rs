use std::time::{Duration, SystemTime, UNIX_EPOCH};

use sync_core::clock::EpochMs;
use sync_server::ports::clock::{Clock, Entropy};

// The host's time in ms since the Unix epoch; a host set before 1970 reads as the epoch itself.
pub struct WallClock;

impl Clock for WallClock {
    fn now(&self) -> EpochMs {
        let since_epoch = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or(Duration::ZERO);

        EpochMs::ZERO.after(since_epoch)
    }
}

// The host's random source, which mints the ids a call with no `requestId` is told apart by.
pub struct OsEntropy;

impl Entropy for OsEntropy {
    fn fill(&self, bytes: &mut [u8]) {
        if let Err(error) = getrandom::fill(bytes) {
            unreachable!("the host gives random bytes: {error}");
        }
    }
}

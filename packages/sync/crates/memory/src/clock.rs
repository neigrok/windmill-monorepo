use std::sync::atomic::{AtomicU64, Ordering};

use sync_core::clock::EpochMs;
use sync_server::ports::clock::Clock;

// Wall time a test or a corpus vector sets, read as the engine's `serverNow`.
pub struct MemoryClock {
    now: AtomicU64,
}

impl MemoryClock {
    pub fn new(now: EpochMs) -> Self {
        Self {
            now: AtomicU64::new(now.get()),
        }
    }

    pub fn set(&self, now: EpochMs) {
        self.now.store(now.get(), Ordering::SeqCst);
    }
}

impl Clock for MemoryClock {
    fn now(&self) -> EpochMs {
        let now = self.now.load(Ordering::SeqCst);
        let Some(now) = EpochMs::new(now) else {
            unreachable!("the clock holds only an EpochMs it was set to");
        };
        now
    }
}

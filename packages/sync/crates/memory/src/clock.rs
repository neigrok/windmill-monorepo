use std::iter;
use std::sync::atomic::{AtomicU64, Ordering};

use sync_core::clock::EpochMs;
use sync_server::ports::clock::{Clock, Entropy};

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

// Bytes a test can name in place of random ones: the n-th draw is n, from 1.
#[derive(Default)]
pub struct MemoryEntropy {
    drawn: AtomicU64,
}

impl MemoryEntropy {
    pub fn new() -> Self {
        Self::default()
    }
}

impl Entropy for MemoryEntropy {
    fn fill(&self, bytes: &mut [u8]) {
        let drawn = self.drawn.fetch_add(1, Ordering::SeqCst) + 1;
        let low_bytes = drawn.to_be_bytes().into_iter().rev().chain(iter::repeat(0));
        for (byte, drawn) in bytes.iter_mut().rev().zip(low_bytes) {
            *byte = drawn;
        }
    }
}

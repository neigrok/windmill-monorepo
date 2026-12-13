use std::sync::{Mutex, PoisonError};

use sync_server::ports::publisher::{Frame, Publisher};

// Every frame the engine published, in the order it published them.
#[derive(Default)]
pub struct MemoryPublisher {
    frames: Mutex<Vec<Frame>>,
}

impl MemoryPublisher {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn frames(&self) -> Vec<Frame> {
        self.frames.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

impl Publisher for MemoryPublisher {
    fn publish(&self, frames: &[Frame]) {
        let mut published = self.frames.lock().unwrap_or_else(PoisonError::into_inner);
        published.extend_from_slice(frames);
    }
}

use std::collections::BTreeMap;

// The live sockets as one moment finds them, and every close so far by its reason.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LiveMetrics {
    sockets: usize,
    subscriptions: usize,
    queued_frames: usize,
    queued_bytes: usize,
    longest_queue: usize,
    closes: BTreeMap<&'static str, u64>,
}

impl LiveMetrics {
    pub fn new(closes: BTreeMap<&'static str, u64>) -> Self {
        Self {
            closes,
            ..Self::default()
        }
    }

    // One more open socket, with how many scopes it follows and what its queue holds.
    pub fn with_socket(self, subscriptions: usize, frames: usize, bytes: usize) -> Self {
        Self {
            sockets: self.sockets + 1,
            subscriptions: self.subscriptions + subscriptions,
            queued_frames: self.queued_frames + frames,
            queued_bytes: self.queued_bytes + bytes,
            longest_queue: self.longest_queue.max(frames),
            closes: self.closes,
        }
    }

    pub fn sockets(&self) -> usize {
        self.sockets
    }

    pub fn subscriptions(&self) -> usize {
        self.subscriptions
    }

    pub fn queued_frames(&self) -> usize {
        self.queued_frames
    }

    pub fn queued_bytes(&self) -> usize {
        self.queued_bytes
    }

    pub fn longest_queue(&self) -> usize {
        self.longest_queue
    }

    pub fn closes(&self) -> &BTreeMap<&'static str, u64> {
        &self.closes
    }
}

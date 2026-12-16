use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use sync_core::limits::{ByteCount, PULL_MAX_BYTES, PUSH_MAX_BYTES};
use sync_server::envelope::Answer;

use crate::live::sockets::SocketEnd;
use crate::written::Written;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    Hello,
    Push,
    Pull,
    Live,
}

impl Operation {
    pub fn name(self) -> &'static str {
        match self {
            Self::Hello => "hello",
            Self::Push => "push",
            Self::Pull => "pull",
            Self::Live => "live",
        }
    }

    // The longest body its action takes.
    pub fn max_bytes(self) -> ByteCount {
        match self {
            Self::Hello | Self::Live => ByteCount::new(0),
            Self::Push => PUSH_MAX_BYTES,
            Self::Pull => PULL_MAX_BYTES,
        }
    }
}

// The one line a request leaves, written as the last of its answer is, or as its connection ends before
// that. It names no account, address, scope or token.
pub struct RequestLine {
    operation: Operation,
    addressed: bool,
    began: Instant,
    received: usize,
    outcome: &'static str,
    status: Option<u16>,
    length: usize,
    written: Written,
}

impl RequestLine {
    // `addressed` is whether its client's address was found where the service says it is.
    pub fn new(operation: Operation, addressed: bool) -> Self {
        Self {
            operation,
            addressed,
            began: Instant::now(),
            received: 0,
            outcome: "unanswered",
            status: None,
            length: 0,
            written: Written::new(),
        }
    }

    pub fn written(&self) -> &Written {
        &self.written
    }

    // More of the request's body, kept or not.
    pub fn receive(&mut self, bytes: usize) {
        self.received += bytes;
    }

    pub fn settle(&mut self, outcome: &'static str) {
        self.outcome = outcome;
    }

    pub fn answer(&mut self, outcome: &'static str, answer: &Answer) {
        self.outcome = outcome;
        self.status = Some(answer.status().get());
        self.length = answer.body().as_str().len();
    }

    pub fn answer_bare(&mut self, outcome: &'static str, status: u16) {
        self.outcome = outcome;
        self.status = Some(status);
    }
}

impl Drop for RequestLine {
    fn drop(&mut self) {
        let sent = self.written.bytes();
        let untaken = sent < self.length;

        tracing::info!(
            operation = self.operation.name(),
            outcome = if untaken { "untaken" } else { self.outcome },
            status = self.status,
            addressed = self.addressed,
            received = self.received,
            sent,
            micros = self.began.elapsed().as_micros(),
            "a sync request ended"
        );
    }
}

// The one line a live socket leaves, written as it is let go of: how it ended and the code its client was
// sent, how long it lasted and what passed on it. One let go of before it ended was cut with its runtime. It
// names no account, address, scope or token. Its reads and its writes count apart, side by side.
pub struct SocketLine {
    began: Instant,
    end: SocketEnd,
    sent: AtomicUsize,
    sent_bytes: AtomicUsize,
    received: AtomicUsize,
    ignored: AtomicUsize,
}

impl SocketLine {
    pub fn new() -> Self {
        Self {
            began: Instant::now(),
            end: SocketEnd::Cut,
            sent: AtomicUsize::new(0),
            sent_bytes: AtomicUsize::new(0),
            received: AtomicUsize::new(0),
            ignored: AtomicUsize::new(0),
        }
    }

    // One whole text of this many bytes was written.
    pub fn send(&self, bytes: usize) {
        self.sent.fetch_add(1, Ordering::Relaxed);
        self.sent_bytes.fetch_add(bytes, Ordering::Relaxed);
    }

    // What its inbox has taken so far, and ignored of it.
    pub fn read(&self, received: usize, ignored: usize) {
        self.received.store(received, Ordering::Relaxed);
        self.ignored.store(ignored, Ordering::Relaxed);
    }

    pub fn end(&mut self, end: SocketEnd) {
        self.end = end;
    }
}

impl Default for SocketLine {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for SocketLine {
    fn drop(&mut self) {
        tracing::info!(
            reason = self.end.name(),
            code = self.end.code().map(u16::from),
            micros = self.began.elapsed().as_micros(),
            sent = self.sent.load(Ordering::Relaxed),
            sent_bytes = self.sent_bytes.load(Ordering::Relaxed),
            received = self.received.load(Ordering::Relaxed),
            ignored = self.ignored.load(Ordering::Relaxed),
            "a live socket ended"
        );
    }
}

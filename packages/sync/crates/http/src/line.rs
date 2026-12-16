use std::time::Instant;

use sync_core::limits::{ByteCount, PULL_MAX_BYTES, PUSH_MAX_BYTES};
use sync_server::envelope::Answer;

use crate::written::Written;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    Hello,
    Push,
    Pull,
}

impl Operation {
    pub fn name(self) -> &'static str {
        match self {
            Self::Hello => "hello",
            Self::Push => "push",
            Self::Pull => "pull",
        }
    }

    // The longest body its action takes.
    pub fn max_bytes(self) -> ByteCount {
        match self {
            Self::Hello => ByteCount::new(0),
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

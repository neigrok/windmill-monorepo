use std::fmt;
use std::future::{Future, poll_fn};
use std::pin::pin;
use std::sync::Arc;
use std::task::Poll;
use std::time::Duration;

use sync_core::clock::EpochMs;
use sync_core::jcs::Canonical;
use tokio::time;

use crate::live::socket::Socket;
use crate::ports::clock::Clock;

// Why a live socket ends, with what decided it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseReason {
    // Its queue could not hold the next frame beside what its client had not read.
    SlowReader { frames: usize, bytes: usize },
    // Its client asked for more than may wait its turn.
    TooManyRequests { bytes: usize, max: usize },
    TooManySubscriptions { max: usize },
    SessionRevoked,
    SessionExpired { at: EpochMs },
    // The store did not say who reads what a `sub` named, so the client cannot tell what it follows.
    Unavailable,
    // Its door let go of it: the connection ended, or its upgrade never became one.
    Departed,
}

impl CloseReason {
    // The reason alone, as a metric or a log field keeps it.
    pub fn name(self) -> &'static str {
        match self {
            Self::SlowReader { .. } => "slow-reader",
            Self::TooManyRequests { .. } => "too-many-requests",
            Self::TooManySubscriptions { .. } => "too-many-subscriptions",
            Self::SessionRevoked => "session-revoked",
            Self::SessionExpired { .. } => "session-expired",
            Self::Unavailable => "unavailable",
            Self::Departed => "departed",
        }
    }
}

impl fmt::Display for CloseReason {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SlowReader { frames, bytes } => write!(
                formatter,
                "its queue has no room for the next frame: {frames} of {bytes} bytes wait to be read"
            ),
            Self::TooManyRequests { bytes, max } => write!(
                formatter,
                "the requests it has yet to carry out take {bytes} bytes, more than {max}"
            ),
            Self::TooManySubscriptions { max } => {
                write!(formatter, "it asked to follow more than {max} scopes")
            }
            Self::SessionRevoked => formatter.write_str("a session it was opened on was revoked"),
            Self::SessionExpired { at } => {
                write!(
                    formatter,
                    "a session it was opened on expired at {}",
                    at.get()
                )
            }
            Self::Unavailable => formatter.write_str("the store did not answer its sub"),
            Self::Departed => formatter.write_str("its door let go of it"),
        }
    }
}

// What a live socket sends, in order, for its door to write. Once the socket closes it gives the reason and
// nothing else.
pub struct Outbox {
    socket: Arc<Socket>,
    clock: Arc<dyn Clock>,
}

impl Outbox {
    pub(crate) fn new(socket: Arc<Socket>, clock: Arc<dyn Clock>) -> Self {
        Self { socket, clock }
    }

    // The next text to send, as soon as there is one. Dropped while it waits, it loses none.
    pub async fn next(&mut self) -> Result<Canonical, CloseReason> {
        loop {
            if let Some(text) = self.take()? {
                return Ok(text);
            }
            self.woken().await;
        }
    }

    // The next text to send, if one waits already.
    pub fn take(&mut self) -> Result<Option<Canonical>, CloseReason> {
        let frame = self.socket.take(self.clock.now())?;
        let served = self.socket.principal().account();
        Ok(frame.map(|frame| frame.text(served)))
    }

    // Runs a write of a text taken here for as long as the socket stays open: one a client does not read is
    // given up the moment the socket closes. Its client may have a part of the text by then, so the door
    // sends nothing after it.
    pub async fn while_open<W: Future>(&mut self, write: W) -> Result<W::Output, CloseReason> {
        let mut write = pin!(write);
        loop {
            let mut woken = pin!(self.woken());
            let polled = poll_fn(|context| {
                let is_woken = woken.as_mut().poll(context).is_ready();
                match self.socket.poll_write(self.clock.now(), write.as_mut(), context) {
                    Ok(Poll::Pending) if !is_woken => Poll::Pending,
                    polled => Poll::Ready(polled),
                }
            });
            if let Poll::Ready(written) = polled.await? {
                return Ok(written);
            }
        }
    }

    // Until the socket has a frame or a reason to close, or its session expires.
    async fn woken(&self) {
        let Some(expires_at) = self.socket.expires_at() else {
            return self.socket.woken().await;
        };

        let left = expires_at.get().saturating_sub(self.clock.now().get());
        let expired = time::timeout(Duration::from_millis(left), self.socket.woken()).await;
        match expired {
            Ok(()) | Err(_) => {}
        }
    }
}

impl Drop for Outbox {
    fn drop(&mut self) {
        self.socket.close(CloseReason::Departed);
        self.socket.forget();
    }
}

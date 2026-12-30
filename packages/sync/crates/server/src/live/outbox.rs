use std::fmt;
use std::future::{Future, poll_fn};
use std::pin::pin;
use std::sync::Arc;
use std::task::Poll;
use std::time::Duration;

use sync_core::clock::EpochMs;
use sync_core::jcs::Canonical;
use sync_core::limits::LIVE_FRAME_BYTES;
use tokio::time::{self, Instant};

use crate::live::socket::Socket;
use crate::ports::clock::Clock;

// Why a live socket ends, with what decided it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseReason {
    // Its queue could not hold the next frame beside what its client had not read.
    SlowReader { frames: usize, bytes: usize },
    // More waited in all sockets than may, and in its client's the most.
    NoRoom { held: usize, max: usize },
    // Its client asked for more than may wait its turn.
    TooManyRequests { bytes: usize, max: usize },
    TooManySubscriptions { max: usize },
    // What all sockets follow took more than it may, and what its client's follow the most.
    TooMuchFollowed { held: usize, max: usize },
    SessionRevoked,
    SessionExpired { at: EpochMs },
    // Nothing whole passed on it either way for this long, so its client is gone.
    Silent { after: Duration },
    // The account it was opened for is erased, whatever session it was opened on.
    AccountErased,
    // Whose trees its account is shown changed, so its client asks anew for all it follows.
    AccessChanged,
    // The store did not say who reads what a `sub` named, so the client cannot tell what it follows.
    Unavailable,
    // Its doors stop.
    Stopping,
    // Its client sent a message past `LIVE_FRAME_BYTES`, a non-UTF-8 text, or a WebSocket protocol breach.
    TooLong,
    NotUtf8,
    Broken,
    // Its door let go with no reason: the connection ended, the upgrade failed, or it was cut or unwound by a panic.
    Departed,
}

impl CloseReason {
    // The reason alone, as a metric or a log field keeps it.
    pub fn name(self) -> &'static str {
        match self {
            Self::SlowReader { .. } => "slow-reader",
            Self::NoRoom { .. } => "no-room",
            Self::TooManyRequests { .. } => "too-many-requests",
            Self::TooManySubscriptions { .. } => "too-many-subscriptions",
            Self::TooMuchFollowed { .. } => "too-much-followed",
            Self::SessionRevoked => "session-revoked",
            Self::SessionExpired { .. } => "session-expired",
            Self::Silent { .. } => "silent",
            Self::AccountErased => "account-erased",
            Self::AccessChanged => "access-changed",
            Self::Unavailable => "unavailable",
            Self::Stopping => "stopping",
            Self::TooLong => "too-long",
            Self::NotUtf8 => "not-utf8",
            Self::Broken => "broken",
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
            Self::NoRoom { held, max } => write!(
                formatter,
                "{held} bytes waited in all sockets, more than {max}, and in its client's the most"
            ),
            Self::TooManyRequests { bytes, max } => write!(
                formatter,
                "the requests it has yet to carry out take {bytes} bytes, more than {max}"
            ),
            Self::TooManySubscriptions { max } => {
                write!(formatter, "it asked to follow more than {max} scopes")
            }
            Self::TooMuchFollowed { held, max } => write!(
                formatter,
                "what all sockets follow took {held} bytes, more than {max}, and its client's the most"
            ),
            Self::SessionRevoked => formatter.write_str("a session it was opened on was revoked"),
            Self::SessionExpired { at } => {
                write!(
                    formatter,
                    "a session it was opened on expired at {}",
                    at.get()
                )
            }
            Self::Silent { after } => write!(
                formatter,
                "nothing whole passed on it either way for {} ms",
                after.as_millis()
            ),
            Self::AccountErased => formatter.write_str("the account it was opened for is erased"),
            Self::AccessChanged => formatter.write_str("whose trees its account is shown changed"),
            Self::Unavailable => formatter.write_str("the store did not answer its sub"),
            Self::Stopping => formatter.write_str("its doors stop"),
            Self::TooLong => write!(
                formatter,
                "its client sent a message past {} bytes",
                LIVE_FRAME_BYTES.get()
            ),
            Self::NotUtf8 => formatter.write_str("its client sent a text that is not UTF-8"),
            Self::Broken => formatter.write_str("its client broke the WebSocket protocol"),
            Self::Departed => formatter.write_str("its door let go of it"),
        }
    }
}

// What a live socket sends, in order, for its door to write; once closed, only the reason.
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
        let held = self.socket.take(self.clock.now())?;
        let served = self.socket.principal().account();
        Ok(held.map(|held| held.frame().text(served)))
    }

    // Given up the moment the socket closes, and nothing sent after; until then only its end counts as passing.
    pub async fn while_open<W: Future>(&mut self, write: W) -> Result<W::Output, CloseReason> {
        let mut write = pin!(write);
        self.socket.begin_write();
        loop {
            let mut woken = pin!(self.woken());
            let polled = poll_fn(|context| {
                let is_woken = woken.as_mut().poll(context).is_ready();
                match self.socket.poll_connection(self.clock.now(), write.as_mut(), context) {
                    Ok(Poll::Pending) if !is_woken => Poll::Pending,
                    polled => Poll::Ready(polled),
                }
            });
            if let Poll::Ready(written) = polled.await? {
                self.socket.end_write();
                return Ok(written);
            }
        }
    }

    // Its door ends the socket for its own reason, once its close frame passed or was given up, and writes no more.
    pub fn leave(self, reason: CloseReason) {
        self.socket.close(reason);
    }

    // Until the socket has a frame or a reason to close, its session expires or it goes silent.
    async fn woken(&self) {
        let silent_at = self.socket.silent_at();
        let until = match self.socket.expires_at() {
            Some(expires_at) => {
                let left = expires_at.get().saturating_sub(self.clock.now().get());
                let expiry = Instant::now().checked_add(Duration::from_millis(left));
                expiry.map_or(silent_at, |expiry| expiry.min(silent_at))
            }
            None => silent_at,
        };

        let woken = time::timeout_at(until, self.socket.woken()).await;
        match woken {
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
